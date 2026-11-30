//! End-to-end checks against the public `Core` facade: these are the tests that
//! would catch a regression in the sampler/PTY wiring that a unit test misses.

use std::time::{Duration, Instant};

use edex_core::{config::Settings, Core, CoreError, PtySpec};
use edex_proto::CoreEvent;

fn fast_settings() -> Settings {
    let mut settings = Settings::default();
    settings.sample_interval_ms = 250;
    settings.top_processes = 8;
    settings
}

#[test]
fn core_streams_snapshots_with_expected_shape() {
    let core = Core::start(fast_settings()).expect("core starts");
    let rx = core.subscribe();

    let snap = loop {
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(CoreEvent::Snapshot(s)) => break s,
            Ok(_) => continue,
            Err(e) => panic!("no snapshot within 5s: {e}"),
        }
    };

    assert!(snap.mem.total >= snap.mem.used, "memory totals are coherent");
    assert_eq!(snap.cpu.per_core.len(), snap.cpu.cores);
    assert!(snap.ts_ms > 0);
    assert!(!snap.host.is_empty());
    assert!(snap.procs.len() <= 8);

    // Two consecutive snapshots must advance the timestamp.
    let first_ts = snap.ts_ms;
    let next = loop {
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(CoreEvent::Snapshot(s)) => break s,
            Ok(_) => continue,
            Err(e) => panic!("second snapshot missing: {e}"),
        }
    };
    assert!(next.ts_ms >= first_ts);
}

#[test]
fn replayed_snapshot_is_available_to_late_joiners() {
    let core = Core::start(fast_settings()).expect("core starts");
    let deadline = Instant::now() + Duration::from_secs(5);
    while core.snapshot().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(core.snapshot().is_some(), "latest snapshot must be cached");
}

#[test]
fn unknown_pty_session_reports_a_typed_error() {
    let core = Core::start(fast_settings()).expect("core starts");
    let err = core.pty().resize("ghost", 80, 24).unwrap_err();
    assert!(matches!(err, CoreError::NoSuchSession(_)));
}

#[test]
#[cfg(windows)]
fn pty_session_round_trips_through_the_core() {
    use base64::Engine as _;

    let core = Core::start(fast_settings()).expect("core starts");
    let rx = core.subscribe();

    let mut spec = PtySpec::new("it", "cmd.exe").headless();
    spec.args = vec!["/k".into()];
    core.pty().open(spec).expect("pty opens");

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut text = String::new();
    let mut attempt = 0;
    while Instant::now() < deadline && !text.contains("edex-core-ok") {
        attempt += 1;
        let _ = core
            .pty()
            .write("it", format!("echo edex-core-ok-{attempt}\r\n").as_bytes());

        let slice = Instant::now() + Duration::from_millis(800);
        while Instant::now() < slice {
            if let Ok(CoreEvent::PtyData { data, .. }) =
                rx.recv_timeout(Duration::from_millis(100))
            {
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) {
                    text.push_str(&String::from_utf8_lossy(&bytes));
                }
            }
        }
    }

    assert!(text.contains("edex-core-ok"), "terminal output: {text:?}");

    // Closing must reap the session instead of leaking a thread + ConPTY handle.
    core.pty().write("it", b"exit\r\n").ok();
    core.pty().close("it").ok();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !core.pty().sessions().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        core.pty().sessions().is_empty(),
        "session should be reaped after close"
    );
}
