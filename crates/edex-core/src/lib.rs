#![forbid(unsafe_code)]
//! The eDEX core: everything the UI should not have to be trusted with.
//!
//! Design rules that make the "swap the UI, keep the kernel" claim real:
//!
//! * no Tauri, no webview, no windowing dependency in this crate;
//! * no async runtime — threads and channels are enough for a 1 Hz sampler plus
//!   a handful of PTYs, and they keep the crate testable with plain `cargo test`;
//! * all frontends talk through [`edex_proto`] types, so the Tauri shell and a
//!   future `edexd` daemon are interchangeable.

pub mod bus;
pub mod config;
pub mod error;
pub mod fs;
pub mod net;
pub mod netprobe;
pub mod paths;
pub mod process;
pub mod pty;
pub mod sampler;
pub mod shellenv;
pub mod sync;

pub use bus::EventBus;
pub use config::Settings;
pub use error::{CoreError, Result};
pub use pty::{PtyManager, PtySpec};
pub use sampler::{LatestSnapshot, Sampler, SamplerConfig};

use std::sync::{Arc, Mutex, RwLock};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use crossbeam_channel::Receiver;
use edex_proto::{
    ConnEntry, CoreCommand, CoreEvent, DirListing, LatencyReport, NetLocation, NetworkInfo,
    NoticeLevel, Snapshot,
};

/// Owns every background component and is what the shell holds in its app state.
pub struct Core {
    settings: RwLock<Settings>,
    bus: EventBus,
    latest: LatestSnapshot,
    pty: PtyManager,
    sampler: Mutex<Option<Sampler>>,
    locator: netprobe::Locator,
    netinfo: Mutex<Option<(std::time::Instant, NetworkInfo)>>,
}

impl Core {
    /// Boots the sampler and the PTY manager. Never blocks longer than the first
    /// `sysinfo` scan.
    pub fn start(settings: Settings) -> Result<Self> {
        let bus = EventBus::new();
        let latest = sampler::latest_slot();
        let config = SamplerConfig::from(&settings);
        let sampler = Sampler::spawn(EventBus::clone(&bus), Arc::clone(&latest), config)?;
        let pty = PtyManager::new(bus.clone());

        Ok(Self {
            settings: RwLock::new(settings),
            bus,
            latest,
            pty,
            sampler: Mutex::new(Some(sampler)),
            locator: netprobe::Locator::new(),
            netinfo: Mutex::new(None),
        })
    }

    pub fn subscribe(&self) -> Receiver<CoreEvent> {
        self.bus.subscribe()
    }

    pub fn settings(&self) -> Settings {
        crate::sync::read(&self.settings).clone()
    }

    /// Newest snapshot, so a window that opens late still paints immediately.
    pub fn snapshot(&self) -> Option<Snapshot> {
        crate::sync::lock(&self.latest).clone()
    }

    pub fn pty(&self) -> &PtyManager {
        &self.pty
    }

    /// One directory for the file manager. `None` means "the home directory".
    pub fn list_dir(&self, path: Option<&str>) -> Result<DirListing> {
        fs::list(&fs::resolve(path))
    }

    pub fn home_dir(&self) -> String {
        fs::home_dir().display().to_string()
    }

    /// Socket table for the network panel, already sorted and capped.
    pub fn connections(&self, limit: usize) -> Vec<ConnEntry> {
        net::connections(limit)
    }

    /// TCP-handshake latency to a few anycast resolvers (see `netprobe`).
    pub fn probe_latency(&self) -> Vec<LatencyReport> {
        netprobe::probe()
    }

    /// Public IP + city/ISP, cached for half an hour. `None` when offline.
    pub fn location(&self) -> Option<NetLocation> {
        self.locator.locate()
    }

    /// Gateway + DNS, cached for a minute: they are read by spawning `route`
    /// and `reg`, which is far too expensive for the 1 Hz repaint.
    pub fn network_info(&self) -> NetworkInfo {
        let mut cache = crate::sync::lock(&self.netinfo);
        if let Some((at, info)) = cache.as_ref() {
            if at.elapsed() < std::time::Duration::from_secs(60) {
                return info.clone();
            }
        }
        let info = net::network_info();
        *cache = Some((std::time::Instant::now(), info.clone()));
        info
    }

    /// Validates and stores new settings, persists them, and returns the values
    /// actually in effect (clamped/fallback), so the UI never shows a lie.
    pub fn apply_settings(&self, incoming: Settings) -> Result<Settings> {
        let mut next = incoming;

        next.term_font_size = next.term_font_size.clamp(8, 40);
        next.sample_interval_ms = next.sample_interval_ms.clamp(250, 10_000);
        next.top_processes = next.top_processes.clamp(1, 512);
        if next.theme.trim().is_empty() {
            next.theme = Settings::default().theme;
        }
        if next.keyboard.trim().is_empty() {
            next.keyboard = Settings::default().keyboard;
        }
        if !std::path::Path::new(&next.cwd).is_dir() {
            next.cwd = Settings::default().cwd;
        }
        if next.shell.trim().is_empty() {
            next.shell = Settings::default().shell;
        }

        {
            let mut current = crate::sync::write(&self.settings);
            *current = next.clone();
        }

        // A read-only profile must not make the settings dialog fail: the values
        // are live for this session either way, we just cannot persist them.
        if let Err(err) = self.save_settings() {
            tracing::warn!(%err, "settings applied but not persisted");
        }

        Ok(next)
    }

    /// Base64 tail of a PTY session, for a UI that attached after the shell
    /// already printed its banner.
    pub fn pty_replay(&self, session: &str) -> Result<String> {
        let bytes = self.pty.replay(session)?;
        Ok(B64.encode(bytes))
    }
    /// Pushes a user-facing message; also used as the boot log transport.
    pub fn notice(&self, level: NoticeLevel, message: impl Into<String>) {
        let silent = !crate::sync::read(&self.settings).audio;
        self.bus.send(CoreEvent::Notice {
            level,
            message: message.into(),
            silent,
        });
    }

    pub fn set_theme(&self, id: &str) {
        let mut settings = crate::sync::write(&self.settings);
        settings.theme = id.to_string();
    }

    /// Applies one frontend command. This is the single entry point the Tauri
    /// handlers and the future IPC daemon both call.
    pub fn dispatch(&self, command: CoreCommand) -> Result<()> {
        match command {
            CoreCommand::PtyOpen {
                session,
                shell,
                cwd,
                cols,
                rows,
            } => {
                let settings = self.settings();
                let mut spec = PtySpec::new(session, shell.unwrap_or(settings.shell));
                spec.cwd = Some(cwd.unwrap_or(settings.cwd));
                spec.cols = cols;
                spec.rows = rows;
                self.pty.open(spec)
            }
            CoreCommand::PtyInput { session, data } => {
                let bytes = B64
                    .decode(data.as_bytes())
                    .map_err(|e| CoreError::BadPayload(format!("pty_input: {e}")))?;
                self.pty.write(&session, &bytes)
            }
            CoreCommand::PtyResize { session, cols, rows } => {
                self.pty.resize(&session, cols, rows)
            }
            CoreCommand::PtyClose { session } => self.pty.close(&session),
            CoreCommand::SetTheme { id } => {
                self.set_theme(&id);
                Ok(())
            }
        }
    }

    /// Persists the current settings (theme changes, window mode, ...). Tries the
    /// profile first, then a portable file next to the binary.
    pub fn save_settings(&self) -> Result<()> {
        let settings = self.settings();
        let mut last_error = None;
        for path in paths::settings_candidates() {
            match settings.save(&path) {
                Ok(()) => return Ok(()),
                Err(err) => last_error = Some(err),
            }
        }
        Err(last_error.unwrap_or_else(|| {
            CoreError::Settings("no writable location for settings.json".into())
        }))
    }

    /// Reads the first existing settings file, otherwise defaults — and writes
    /// them to the first writable location so the user has something to edit.
    pub fn load_settings() -> Settings {
        for path in paths::settings_candidates() {
            if path.is_file() {
                return Settings::load_or_default(&path);
            }
        }

        let defaults = Settings::default();
        for path in paths::settings_candidates() {
            if defaults.save(&path).is_ok() {
                break;
            }
        }
        defaults
    }

    /// Stops background work and closes every PTY. `&self` on purpose: the serve
    /// shell holds the core in an `Arc` and still has to shut down cleanly on
    /// Ctrl+C, otherwise PowerShell children outlive the server.
    pub fn shutdown(&self) {
        if let Some(mut sampler) = crate::sync::lock(&self.sampler).take() {
            sampler.stop();
        }
        for session in self.pty.sessions() {
            let _ = self.pty.close(&session);
        }
        self.bus.send(CoreEvent::Notice {
            level: NoticeLevel::Info,
            message: "core offline".to_string(),
            silent: true,
        });
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn starts_and_exposes_a_snapshot_eventually() {
        let mut settings = Settings::default();
        settings.sample_interval_ms = 250;
        let core = Core::start(settings).expect("core starts");
        let rx = core.subscribe();

        let snapshot = loop {
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(CoreEvent::Snapshot(s)) => break s,
                Ok(_) => continue,
                Err(e) => panic!("no snapshot: {e}"),
            }
        };

        assert!(snapshot.mem.total > 0);
        assert!(core.snapshot().is_some());
    }

    #[test]
    fn theme_changes_are_visible_in_settings() {
        let core = Core::start(Settings::default()).expect("core starts");
        assert_ne!(core.settings().theme, "matrix");
        core.dispatch(CoreCommand::SetTheme {
            id: "matrix".into(),
        })
        .unwrap();
        assert_eq!(core.settings().theme, "matrix");
    }

    #[test]
    fn bad_base64_is_an_error_not_a_panic() {
        let core = Core::start(Settings::default()).expect("core starts");
        let err = core
            .dispatch(CoreCommand::PtyInput {
                session: "main".into(),
                data: "!!!not base64!!!".into(),
            })
            .unwrap_err();
        assert!(matches!(err, CoreError::BadPayload(_)));
    }

    #[test]
    fn file_manager_starts_at_home_and_can_jump() {
        let core = Core::start(Settings::default()).expect("core starts");
        let listing = core.list_dir(None).expect("home lists");
        assert_eq!(listing.path, core.home_dir());

        let here = core
            .list_dir(Some(env!("CARGO_MANIFEST_DIR")))
            .expect("crate dir lists");
        assert!(here.entries.iter().any(|e| e.name == "Cargo.toml"));
        assert!(!here.drives.is_empty(), "at least one drive should exist");
    }

    #[test]
    fn connection_cap_is_respected() {
        let core = Core::start(Settings::default()).expect("core starts");
        assert!(core.connections(3).len() <= 3);
    }

    #[test]
    fn apply_settings_clamps_and_persists() {
        let core = Core::start(Settings::default()).expect("core starts");

        let mut incoming = Settings::default();
        incoming.term_font_size = 999;
        incoming.sample_interval_ms = 1;
        incoming.top_processes = 10_000;
        incoming.theme = "  ".into();
        incoming.cwd = "D:\\this-does-not-exist-edex".into();

        let applied = core.apply_settings(incoming).expect("settings apply");
        assert_eq!(applied.term_font_size, 40);
        assert_eq!(applied.sample_interval_ms, 250);
        assert_eq!(applied.top_processes, 512);
        assert_eq!(applied.theme, Settings::default().theme);
        assert_eq!(applied.cwd, Settings::default().cwd);

        // The stored copy is the clamped one, not the request.
        assert_eq!(core.settings().term_font_size, 40);
    }

    #[test]
    fn latency_probe_always_reports_every_target() {
        let core = Core::start(Settings::default()).expect("core starts");
        let reports = core.probe_latency();
        assert_eq!(reports.len(), 3);
        assert!(reports.iter().all(|report| !report.target.is_empty()));
    }
}
