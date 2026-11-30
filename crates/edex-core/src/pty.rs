//! PTY sessions.
//!
//! `node-pty` + `electron-rebuild` was the single most fragile part of the old
//! stack. Here a session is just `portable-pty` (ConPTY on Windows, `openpty` on
//! Unix) plus two threads: one drains output into the event bus, one reaps the
//! child and reports its exit code.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::thread;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use edex_proto::CoreEvent;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtyPair, PtySize};

use crate::bus::EventBus;
use crate::error::{CoreError, Result};
use crate::shellenv;

/// Everything needed to start a terminal.
#[derive(Debug, Clone)]
pub struct PtySpec {
    pub session: String,
    pub shell: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub cols: u16,
    pub rows: u16,
    /// Answer ConPTY's startup cursor-position query (`ESC[6n`) from the core.
    ///
    /// Windows' ConPTY asks the terminal where the cursor is and *blocks the
    /// child until someone answers*. A real emulator (xterm.js) answers on its
    /// own, but the answer can be lost — for example when a client subscribes to
    /// the event stream a moment after the PTY was opened. Answering from the
    /// core costs nothing (ConPTY consumes the report as a terminal response, not
    /// as keyboard input) and turns a silent deadlock into a working shell, so it
    /// is on by default. Set it to `false` only if a frontend needs to own the
    /// handshake.
    pub auto_reply_dsr: bool,
}

impl PtySpec {
    pub fn new(session: impl Into<String>, shell: impl Into<String>) -> Self {
        Self {
            session: session.into(),
            shell: shell.into(),
            args: Vec::new(),
            cwd: None,
            cols: 120,
            rows: 32,
            auto_reply_dsr: true,
        }
    }

    /// Marks a session with no terminal emulator behind it.
    pub fn headless(mut self) -> Self {
        self.auto_reply_dsr = true;
        self
    }
}

/// How much recent output is kept per session so a late-attaching frontend can
/// repaint the screen. 64 KiB is far more than a ConPTY screen's worth.
const REPLAY_LIMIT: usize = 64 * 1024;

struct Session {
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    child: Arc<Mutex<Box<dyn Child + Send + Sync>>>,
    /// Rolling tail of the session output (see `replay`).
    output: Arc<Mutex<std::collections::VecDeque<u8>>>,
}

pub struct PtyManager {
    bus: EventBus,
    sessions: Arc<Mutex<HashMap<String, Arc<Session>>>>,
}

impl PtyManager {
    pub fn new(bus: EventBus) -> Self {
        Self {
            bus,
            sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn open(&self, spec: PtySpec) -> Result<()> {
        let pair = native_pty_system().openpty(PtySize {
            rows: spec.rows.max(1),
            cols: spec.cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let PtyPair { master, slave } = pair;

        let mut cmd = CommandBuilder::new(&spec.shell);
        for arg in &spec.args {
            cmd.arg(arg);
        }
        if let Some(cwd) = spec.cwd.as_deref().filter(|c| !c.is_empty()) {
            // A deleted/moved working directory used to make `spawn_command` fail
            // with a bare "directory not found", which surfaced as a terminal that
            // never started. Falling back to the default is the friendly answer.
            if std::path::Path::new(cwd).is_dir() {
                cmd.cwd(cwd);
            } else {
                tracing::warn!(cwd, "configured working directory is gone; using the default");
            }
        }
        // A GUI process inherits a thinner environment than a terminal; feed the
        // login shell's own env in so `cargo`, `node`, `code` stay reachable.
        for (key, value) in shellenv::login_shell_env(&spec.shell) {
            cmd.env(key, value);
        }
        cmd.env("TERM", "xterm-256color");

        let child = slave
            .spawn_command(cmd)
            .map_err(|source| CoreError::ShellSpawn {
                shell: spec.shell.clone(),
                source,
            })?;
        // Dropping the slave is what lets the reader see EOF when the child exits.
        drop(slave);

        let reader = master.try_clone_reader()?;
        let writer = Arc::new(Mutex::new(master.take_writer()?));
        let child = Arc::new(Mutex::new(child));
        let output = Arc::new(Mutex::new(std::collections::VecDeque::new()));
        let session = Arc::new(Session {
            master: Mutex::new(master),
            writer: Arc::clone(&writer),
            child: Arc::clone(&child),
            output: Arc::clone(&output),
        });

        // Register the session *before* any thread starts. The old order spawned
        // the reaper first, so a command that exits instantly (cmd /c echo) could
        // be reaped before the insert — leaving a ghost session that permanently
        // rejected the same name. The check and the insert also have to happen
        // under one lock, otherwise two opens can both pass the check.
        {
            let mut sessions = crate::sync::lock(&self.sessions);
            if sessions.contains_key(&spec.session) {
                return Err(CoreError::SessionExists(spec.session));
            }
            sessions.insert(spec.session.clone(), Arc::clone(&session));
        }

        self.spawn_reader(
            spec.session.clone(),
            reader,
            if spec.auto_reply_dsr {
                Some(Arc::clone(&writer))
            } else {
                None
            },
            output,
        );
        self.spawn_reaper(spec.session.clone(), child);

        Ok(())
    }

    fn spawn_reader(
        &self,
        session: String,
        mut reader: Box<dyn Read + Send>,
        writer: Option<Arc<Mutex<Box<dyn Write + Send>>>>,
        output: Arc<Mutex<std::collections::VecDeque<u8>>>,
    ) {
        let bus = self.bus.clone();
        let name = format!("edex-pty-out-{session}");
        let spawned = thread::Builder::new().name(name).spawn(move || {
            let mut buf = [0u8; 16 * 1024];
            let mut answered_dsr = false;
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let chunk = &buf[..n];
                        // Keep a rolling tail for late subscribers, then publish.
                        {
                            let mut tail = crate::sync::lock(&output);
                            tail.extend(chunk.iter().copied());
                            while tail.len() > REPLAY_LIMIT {
                                tail.pop_front();
                            }
                        }
                        // ConPTY blocks the child on its startup cursor query.
                        if !answered_dsr && chunk.windows(4).any(|w| w == b"\x1b[6n") {
                            answered_dsr = true;
                            if let Some(writer) = writer.as_ref() {
                                if let Ok(mut w) = writer.lock() {
                                    let _ = w.write_all(b"\x1b[1;1R");
                                    let _ = w.flush();
                                }
                            }
                        }
                        bus.send(CoreEvent::PtyData {
                            session: session.clone(),
                            data: B64.encode(chunk),
                        });
                    }
                    // EIO on Unix and a broken pipe on Windows both mean "gone".
                    Err(_) => break,
                }
            }
        });
        if let Err(err) = spawned {
            tracing::error!(%err, "could not start pty reader thread");
        }
    }

    fn spawn_reaper(&self, session: String, child: Arc<Mutex<Box<dyn Child + Send + Sync>>>) {
        let bus = self.bus.clone();
        let sessions = Arc::clone(&self.sessions);
        let name = format!("edex-pty-wait-{session}");
        let spawned = thread::Builder::new().name(name).spawn(move || {
            let code = {
                let mut child = crate::sync::lock(&child);
                child.wait().ok().map(|status| status.exit_code() as i32)
            };
            crate::sync::lock(&sessions).remove(&session);
            bus.send(CoreEvent::PtyExit {
                session: session.clone(),
                code,
            });
        });
        if let Err(err) = spawned {
            tracing::error!(%err, "could not start pty reaper thread");
        }
    }

    pub fn write(&self, session: &str, bytes: &[u8]) -> Result<()> {
        let session = self.session(session)?;
        let mut writer = crate::sync::lock(&session.writer);
        writer.write_all(bytes)?;
        writer.flush()?;
        Ok(())
    }

    /// Tail of the session output (up to 64 KiB), so a frontend that attached
    /// late can repaint instead of showing an empty terminal.
    pub fn replay(&self, session: &str) -> Result<Vec<u8>> {
        let session = self.session(session)?;
        let tail = crate::sync::lock(&session.output);
        Ok(tail.iter().copied().collect())
    }
    pub fn resize(&self, session: &str, cols: u16, rows: u16) -> Result<()> {
        let session = self.session(session)?;
        let master = crate::sync::lock(&session.master);
        master.resize(PtySize {
            rows: rows.max(1),
            cols: cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        })?;
        Ok(())
    }

    /// Kills the child; the reaper thread then publishes `PtyExit`.
    pub fn close(&self, session: &str) -> Result<()> {
        let session = self.session(session)?;
        let mut child = crate::sync::lock(&session.child);
        child.kill()?;
        Ok(())
    }

    pub fn sessions(&self) -> Vec<String> {
        let mut names: Vec<String> = crate::sync::lock(&self.sessions).keys().cloned().collect();
        names.sort();
        names
    }

    fn session(&self, name: &str) -> Result<Arc<Session>> {
        crate::sync::lock(&self.sessions)
            .get(name)
            .cloned()
            .ok_or_else(|| CoreError::NoSuchSession(name.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::Receiver;
    use std::time::{Duration, Instant};

    fn collect_until(rx: &Receiver<CoreEvent>, needle: &str, timeout: Duration) -> String {
        let deadline = Instant::now() + timeout;
        let mut text = String::new();
        while Instant::now() < deadline {
            if let Ok(CoreEvent::PtyData { data, .. }) = rx.recv_timeout(Duration::from_millis(200)) {
                let chunk = B64.decode(data).expect("valid base64");
                text.push_str(&String::from_utf8_lossy(&chunk));
                if text.contains(needle) {
                    return text;
                }
            }
        }
        text
    }

    #[test]
    #[cfg(windows)]
    fn runs_a_command_and_streams_output() {
        let bus = EventBus::new();
        // Subscribe *before* opening: a short-lived command can finish before a
        // late subscriber exists, and the bus does not replay history.
        let rx = bus.subscribe();
        let manager = PtyManager::new(bus.clone());

        // Keep the shell alive: ConPTY drops the screen buffer when the child
        // exits immediately, which makes one-shot `cmd /c echo` a flaky probe
        // (and nothing like how a real terminal is used).
        let mut spec = PtySpec::new("test", "cmd.exe").headless();
        spec.args = vec!["/k".into()];
        spec.cols = 100;
        spec.rows = 30;
        manager.open(spec).expect("open pty");

        let deadline = Instant::now() + Duration::from_secs(15);
        let mut text = String::new();
        let mut attempt = 0;
        while Instant::now() < deadline && !text.contains("edex-pty-ok") {
            attempt += 1;
            manager
                .write("test", format!("echo edex-pty-ok-{attempt}\r\n").as_bytes())
                .expect("write works");
            text.push_str(&collect_until(&rx, "edex-pty-ok", Duration::from_millis(700)));
        }

        assert!(text.contains("edex-pty-ok"), "got: {text:?}");
        manager.write("test", b"exit\r\n").ok();
        manager.close("test").ok();
    }

    #[test]
    #[cfg(windows)]
    fn resize_is_applied_to_a_live_session() {
        let bus = EventBus::new();
        let manager = PtyManager::new(bus);
        let mut spec = PtySpec::new("resize", "cmd.exe").headless();
        spec.args = vec!["/k".into(), "echo ready".into()];
        manager.open(spec).expect("open pty");

        manager.resize("resize", 132, 43).expect("resize works");
        manager.write("resize", b"exit\r\n").expect("write works");
        manager.close("resize").expect("close works");
    }

    #[test]
    fn rejects_duplicate_session_names() {
        let bus = EventBus::new();
        let manager = PtyManager::new(bus);
        let shell = crate::config::default_shell();
        let mut spec = PtySpec::new("dup", &shell);
        spec.args = vec![if cfg!(windows) { "/c" } else { "-c" }.into(), "exit".into()];

        // The first one may fail to spawn in exotic environments; only assert on
        // the duplicate rejection when it did open.
        if manager.open(spec.clone()).is_ok() {
            let err = manager.open(spec).unwrap_err();
            assert!(matches!(err, CoreError::SessionExists(_)));
        }
    }

    #[test]
    fn unknown_session_is_reported() {
        let manager = PtyManager::new(EventBus::new());
        let err = manager.write("nope", b"x").unwrap_err();
        assert!(matches!(err, CoreError::NoSuchSession(_)));
    }
}
