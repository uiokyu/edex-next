//! The sampling loop: one `sysinfo` pass per tick, published as a [`Snapshot`].
//!
//! This replaces the old `_multithread.js` cluster worker. It runs on a plain
//! std thread (no runtime, no async), publishes through the [`EventBus`], and
//! caches the newest snapshot so a late-joining UI can paint immediately instead
//! of waiting a full interval.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use edex_proto::{CoreEvent, CpuSnapshot, DiskSnapshot, MemSnapshot, NetSnapshot, ProcSnapshot, Snapshot};
use sysinfo::{Disks, Networks, ProcessesToUpdate, System};

use crate::bus::EventBus;
use crate::config::Settings;
use crate::error::{CoreError, Result};

pub type LatestSnapshot = Arc<Mutex<Option<Snapshot>>>;

pub fn latest_slot() -> LatestSnapshot {
    Arc::new(Mutex::new(None))
}

#[derive(Debug, Clone)]
pub struct SamplerConfig {
    pub interval: Duration,
    pub top_processes: usize,
}

impl Default for SamplerConfig {
    fn default() -> Self {
        Self {
            interval: Duration::from_millis(1000),
            top_processes: 12,
        }
    }
}

impl From<&Settings> for SamplerConfig {
    fn from(s: &Settings) -> Self {
        Self {
            interval: Duration::from_millis(s.sample_interval_ms.clamp(250, 10_000)),
            top_processes: s.top_processes.clamp(1, 512),
        }
    }
}

/// Owns the sampling thread. Dropping it stops the thread.
pub struct Sampler {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Sampler {
    pub fn spawn(bus: EventBus, latest: LatestSnapshot, cfg: SamplerConfig) -> Result<Self> {
        let mut sys = System::new_all();
        let mut nets = Networks::new_with_refreshed_list();
        let mut disks = Disks::new_with_refreshed_list();

        // Static-ish facts are read once instead of every tick.
        let host = System::host_name().unwrap_or_else(|| "localhost".to_string());
        let os = System::long_os_version()
            .or_else(System::name)
            .unwrap_or_else(|| std::env::consts::OS.to_string());

        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);

        let handle = thread::Builder::new()
            .name("edex-sampler".into())
            .spawn(move || {
                let mut prev_net: HashMap<String, (u64, u64)> = HashMap::new();
                let mut prev_at = Instant::now();
                let mut tick: u64 = 0;

                while !stop_thread.load(Ordering::Relaxed) {
                    tick += 1;

                    sys.refresh_cpu_usage();
                    sys.refresh_memory();
                    sys.refresh_processes(ProcessesToUpdate::All, true);
                    nets.refresh(true);
                    // Disk enumeration is comparatively expensive; 10x slower is plenty.
                    if tick % 10 == 1 {
                        disks.refresh(true);
                    }

                    let elapsed = prev_at.elapsed().as_secs_f64().max(0.001);
                    prev_at = Instant::now();

                    let snap = build(
                        &sys, &nets, &disks, &mut prev_net, elapsed, &cfg, &host, &os,
                    );
                    if let Ok(mut slot) = latest.lock() {
                        *slot = Some(snap.clone());
                    }
                    bus.send(CoreEvent::Snapshot(Box::new(snap)));

                    sleep_until_stopped(&stop_thread, cfg.interval);
                }
            })
            .map_err(CoreError::Io)?;

        Ok(Self {
            stop,
            handle: Some(handle),
        })
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Sleep in small slices so `stop()` returns promptly instead of after a full
/// interval.
fn sleep_until_stopped(stop: &AtomicBool, total: Duration) {
    let deadline = Instant::now() + total;
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        thread::sleep((deadline - now).min(Duration::from_millis(50)));
    }
}

#[allow(clippy::too_many_arguments)]
fn build(
    sys: &System,
    nets: &Networks,
    disks: &Disks,
    prev_net: &mut HashMap<String, (u64, u64)>,
    elapsed_secs: f64,
    cfg: &SamplerConfig,
    host: &str,
    os: &str,
) -> Snapshot {
    let cpus = sys.cpus();
    let per_core: Vec<f32> = cpus.iter().map(|c| c.cpu_usage()).collect();
    let freq_mhz = if cpus.is_empty() {
        0
    } else {
        cpus.iter().map(|c| c.frequency()).sum::<u64>() / cpus.len() as u64
    };
    let load_avg = {
        let l = System::load_average();
        if l.one == 0.0 && l.five == 0.0 && l.fifteen == 0.0 && cfg!(windows) {
            None
        } else {
            Some([l.one as f32, l.five as f32, l.fifteen as f32])
        }
    };

    let cpu = CpuSnapshot {
        brand: cpus.first().map(|c| c.brand().to_string()).unwrap_or_default(),
        cores: cpus.len(),
        usage: sys.global_cpu_usage(),
        per_core,
        freq_mhz,
        load_avg,
    };

    let mem = MemSnapshot {
        total: sys.total_memory(),
        used: sys.used_memory(),
        swap_total: sys.total_swap(),
        swap_used: sys.used_swap(),
    };

    let disk_list: Vec<DiskSnapshot> = disks
        .iter()
        .filter(|d| d.total_space() > 0)
        .map(|d| DiskSnapshot {
            name: d.name().to_string_lossy().to_string(),
            mount: d.mount_point().display().to_string(),
            fs: d.file_system().to_string_lossy().to_string(),
            total: d.total_space(),
            available: d.available_space(),
        })
        .collect();

    let mut net_list: Vec<NetSnapshot> = Vec::new();
    for (name, data) in nets.iter() {
        let iface = name.to_string();
        let total_rx = data.total_received();
        let total_tx = data.total_transmitted();
        let (rx_rate, tx_rate) = match prev_net.get(&iface) {
            Some(&(prx, ptx)) => (
                rate(total_rx.saturating_sub(prx), elapsed_secs),
                rate(total_tx.saturating_sub(ptx), elapsed_secs),
            ),
            None => (0, 0),
        };
        prev_net.insert(iface.clone(), (total_rx, total_tx));
        net_list.push(NetSnapshot {
            interface: iface,
            rx_rate,
            tx_rate,
            total_rx,
            total_tx,
            ips: data
                .ip_networks()
                .iter()
                .map(|net| format!("{}/{}", net.addr, net.prefix))
                .collect(),
        });
    }
    net_list.sort_by(|a, b| b.rx_rate.cmp(&a.rx_rate));

    let mut procs: Vec<ProcSnapshot> = sys
        .processes()
        .values()
        .map(|p| ProcSnapshot {
            pid: p.pid().as_u32(),
            name: p.name().to_string_lossy().to_string(),
            cpu: p.cpu_usage(),
            mem: p.memory(),
        })
        .collect();
    procs.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal));
    procs.truncate(cfg.top_processes);

    Snapshot {
        ts_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
        host: host.to_string(),
        os: os.to_string(),
        uptime_secs: System::uptime(),
        cpu,
        mem,
        disks: disk_list,
        nets: net_list,
        procs,
    }
}

fn rate(delta_bytes: u64, secs: f64) -> u64 {
    (delta_bytes as f64 / secs.max(0.001)) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_is_bytes_per_second() {
        assert_eq!(rate(1024, 1.0), 1024);
        assert_eq!(rate(1024, 0.5), 2048);
        assert_eq!(rate(0, 0.2), 0);
    }

    #[test]
    fn settings_drive_sampler_config() {
        let mut s = Settings::default();
        s.sample_interval_ms = 10; // below floor
        s.top_processes = 9_999;
        let cfg = SamplerConfig::from(&s);
        assert_eq!(cfg.interval, Duration::from_millis(250));
        assert_eq!(cfg.top_processes, 512);
    }

    #[test]
    fn sampler_publishes_a_usable_snapshot() {
        let bus = EventBus::new();
        let rx = bus.subscribe();
        let latest = latest_slot();
        let _sampler = Sampler::spawn(
            bus,
            Arc::clone(&latest),
            SamplerConfig {
                interval: Duration::from_millis(250),
                top_processes: 5,
            },
        )
        .expect("sampler starts");

        let snap = loop {
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(CoreEvent::Snapshot(s)) => break s,
                Ok(_) => continue,
                Err(e) => panic!("no snapshot arrived: {e}"),
            }
        };

        assert!(snap.mem.total > 0, "total memory should be reported");
        assert!(snap.cpu.cores > 0, "logical cores should be reported");
        assert_eq!(snap.cpu.per_core.len(), snap.cpu.cores);
        assert!(!snap.host.is_empty());
        assert!(snap.procs.len() <= 5);
        assert!(latest.lock().unwrap().is_some());
    }
}
