//! Wire types shared by the Rust core and any frontend (Tauri webview today,
//! a native renderer or the `edexd` daemon later).
//!
//! Everything here is plain data + serde. No I/O, no platform code: this crate
//! is the single source of truth for what the core can say and be told, which is
//! what keeps the "Rust core, swap-able UI" promise honest.

use serde::{Deserialize, Serialize};

/// Bumped whenever an existing field changes meaning; additive changes do not bump.
pub const PROTO_VERSION: u32 = 1;

fn is_false(v: &bool) -> bool {
    !*v
}

/// One sampled moment of machine state. Produced at a fixed cadence by
/// `edex-core::sampler`, consumed by whichever UI is attached.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub ts_ms: u64,
    pub host: String,
    pub os: String,
    pub uptime_secs: u64,
    pub cpu: CpuSnapshot,
    pub mem: MemSnapshot,
    pub disks: Vec<DiskSnapshot>,
    pub nets: Vec<NetSnapshot>,
    /// Sorted by CPU usage, already truncated by the core.
    pub procs: Vec<ProcSnapshot>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CpuSnapshot {
    pub brand: String,
    pub cores: usize,
    /// 0..=100, whole-machine average.
    pub usage: f32,
    /// 0..=100 per logical core, same order as the OS reports.
    pub per_core: Vec<f32>,
    pub freq_mhz: u64,
    /// `[1m, 5m, 15m]`; `None` on platforms without a load average.
    pub load_avg: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemSnapshot {
    pub total: u64,
    pub used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskSnapshot {
    pub name: String,
    pub mount: String,
    pub fs: String,
    pub total: u64,
    pub available: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NetSnapshot {
    pub interface: String,
    /// Bytes per second, computed from the previous sample.
    pub rx_rate: u64,
    pub tx_rate: u64,
    pub total_rx: u64,
    pub total_tx: u64,
    /// `addr/prefix` strings, loopback and link-local included.
    pub ips: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnEntry {
    pub proto: String,
    pub local: String,
    pub remote: String,
    pub state: String,
    pub pid: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// Unix milliseconds; `None` when the platform cannot tell.
    pub modified_ms: Option<u64>,
    /// Lower-case extension without the dot, empty for directories.
    pub ext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveInfo {
    pub name: String,
    pub mount: String,
    pub total: u64,
    pub available: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirListing {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<FsEntry>,
    /// Mount points, so the UI can offer a drive bar without a second call.
    pub drives: Vec<DriveInfo>,
}

/// One connectivity probe. `ms` is `None` when the target did not answer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LatencyReport {
    pub target: String,
    pub ms: Option<u32>,
}

impl LatencyReport {
    pub fn reachable(&self) -> bool {
        self.ms.is_some()
    }
}

/// Where the public IP says we are. Filled in best-effort; every field may be
/// empty when the lookup is unavailable (offline, rate limited, blocked).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NetLocation {
    pub ip: String,
    pub city: String,
    pub region: String,
    pub country: String,
    pub isp: String,
    pub lat: f64,
    pub lon: f64,
}

/// Local routing facts: default gateway and configured resolvers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NetworkInfo {
    pub gateway: String,
    pub dns: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcSnapshot {
    pub pid: u32,
    pub name: String,
    /// 0..=100 of one core, as sysinfo reports it.
    pub cpu: f32,
    /// Resident bytes.
    pub mem: u64,
}

/// Anything the core pushes toward a frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CoreEvent {
    Snapshot(Box<Snapshot>),
    /// Terminal bytes, base64 so escape sequences survive a JSON hop intact.
    PtyData { session: String, data: String },
    PtyExit { session: String, code: Option<i32> },
    /// Boot log / audio cue / user-facing message.
    Notice {
        level: NoticeLevel,
        message: String,
        #[serde(default, skip_serializing_if = "is_false")]
        silent: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoticeLevel {
    Info,
    Warn,
    Error,
    Success,
}

/// Commands a frontend can send. Tauri maps these onto `invoke` handlers; the
/// future IPC daemon maps them onto one JSON message per line.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum CoreCommand {
    PtyOpen {
        session: String,
        shell: Option<String>,
        cwd: Option<String>,
        cols: u16,
        rows: u16,
    },
    /// base64-encoded keyboard input.
    PtyInput { session: String, data: String },
    PtyResize { session: String, cols: u16, rows: u16 },
    PtyClose { session: String },
    SetTheme { id: String },
}

/// Serialize an event for transport.
pub fn encode_event(ev: &CoreEvent) -> serde_json::Result<String> {
    serde_json::to_string(ev)
}

/// Parse a command received from a frontend.
pub fn decode_command(raw: &str) -> serde_json::Result<CoreCommand> {
    serde_json::from_str(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snapshot() -> Snapshot {
        Snapshot {
            ts_ms: 1_700_000_000_000,
            host: "edex".into(),
            os: "windows".into(),
            uptime_secs: 42,
            cpu: CpuSnapshot {
                brand: "Test CPU".into(),
                cores: 2,
                usage: 12.5,
                per_core: vec![10.0, 15.0],
                freq_mhz: 3200,
                load_avg: Some([0.5, 0.4, 0.3]),
            },
            mem: MemSnapshot {
                total: 16,
                used: 4,
                swap_total: 8,
                swap_used: 1,
            },
            disks: vec![DiskSnapshot {
                name: "C:".into(),
                mount: "C:\\".into(),
                fs: "NTFS".into(),
                total: 100,
                available: 40,
            }],
            nets: vec![NetSnapshot {
                interface: "Ethernet".into(),
                rx_rate: 1024,
                tx_rate: 512,
                total_rx: 4096,
                total_tx: 2048,
                ips: vec!["192.168.1.10/24".into()],
            }],
            procs: vec![ProcSnapshot {
                pid: 7,
                name: "explorer.exe".into(),
                cpu: 3.0,
                mem: 1024,
            }],
        }
    }

    #[test]
    fn snapshot_round_trips() {
        let snap = sample_snapshot();
        let json = serde_json::to_string(&snap).unwrap();
        let back: Snapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(back.cpu.per_core, snap.cpu.per_core);
        assert_eq!(back.procs[0].pid, 7);
    }

    #[test]
    fn events_are_tagged_for_the_frontend() {
        let ev = CoreEvent::PtyExit {
            session: "main".into(),
            code: Some(0),
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert!(json.contains(r#""type":"pty_exit""#), "{json}");
        assert!(json.contains(r#""session":"main""#), "{json}");

        let notice = CoreEvent::Notice {
            level: NoticeLevel::Warn,
            message: "hi".into(),
            silent: false,
        };
        let json = serde_json::to_string(&notice).unwrap();
        assert!(!json.contains("silent"), "false flags stay off the wire: {json}");
    }

    #[test]
    fn commands_decode_from_json() {
        let cmd = decode_command(
            r#"{"cmd":"pty_resize","session":"main","cols":120,"rows":40}"#,
        )
        .unwrap();
        match cmd {
            CoreCommand::PtyResize { cols, rows, .. } => {
                assert_eq!((cols, rows), (120, 40));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn snapshot_event_boxed_variant_keeps_shape() {
        let ev = CoreEvent::Snapshot(Box::new(sample_snapshot()));
        let json = encode_event(&ev).unwrap();
        let back: CoreEvent = serde_json::from_str(&json).unwrap();
        match back {
            CoreEvent::Snapshot(s) => assert_eq!(s.host, "edex"),
            other => panic!("unexpected {other:?}"),
        }
    }
}
