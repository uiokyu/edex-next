#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Thin Tauri shell.
//!
//! Everything interesting lives in `edex-core`; this crate only owns a window,
//! a handful of `invoke` handlers and the event bridge that forwards core
//! events to the webview. Keeping the shell thin is what allows a daemon or a
//! future native renderer to replace it without touching domain code.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use edex_core::{paths, Core, Settings};
use edex_proto::{ConnEntry, CoreCommand, DirListing, NoticeLevel, Snapshot};
use tauri::{Emitter, Manager, State};

pub struct AppState {
    core: Mutex<Core>,
}

/// Crash/startup log.
///
/// Primary location is `%APPDATA%\edex\desktop.log`; if that cannot be written
/// (restricted token, locked-down profile) the file goes next to the binary,
/// which is always writable for a dev build. A GUI app that dies before its
/// window exists has nowhere else to explain itself.
fn log_paths() -> Vec<PathBuf> {
    let mut paths = vec![paths::data_dir().join("desktop.log")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("edex-desktop.log"));
        }
    }
    paths
}

fn log_line(message: &str) {
    for path in log_paths() {
        if let Some(parent) = path.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                continue;
            }
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(file, "{message}");
            return;
        }
    }
}

fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|loc| format!("{}:{}", loc.file(), loc.line()))
            .unwrap_or_else(|| "unknown".to_string());
        // A backtrace in the log is the difference between "it flashes" and a
        // bug report; consoles do not exist in release builds.
        let backtrace = std::backtrace::Backtrace::force_capture();
        log_line(&format!("PANIC at {location}: {info}\n{backtrace}"));
        default(info);
    }));
}

/// WebView2 needs a writable profile directory. Prefer our own data dir, but
/// fall back to a folder next to the binary when the profile is locked down
/// (this machine's restricted processes cannot create `%APPDATA%\edex`), so the
/// app can still start — and says where the profile went.
fn webview_data_dir() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));

    let candidates = [
        paths::data_dir().join("webview2"),
        exe_dir.join("webview2"),
        std::env::temp_dir().join("edex-webview2"),
    ];

    for candidate in &candidates {
        if ensure_writable(candidate) {
            return candidate.clone();
        }
        log_line(&format!("webview dir not writable: {}", candidate.display()));
    }

    candidates[0].clone()
}

fn ensure_writable(dir: &std::path::Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".edex-write-probe");
    match std::fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Last-resort reporting for a GUI build: a message box beats a silent flash.
#[cfg(windows)]
fn show_error_dialog(title: &str, message: &str) {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hwnd: *mut c_void,
            text: *const u16,
            caption: *const u16,
            flags: u32,
        ) -> i32;
    }

    fn wide(value: &str) -> Vec<u16> {
        std::ffi::OsStr::new(value)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    let text = wide(message);
    let caption = wide(title);
    // MB_ICONERROR | MB_OK
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), 0x10) };
}

#[cfg(not(windows))]
fn show_error_dialog(_title: &str, message: &str) {
    eprintln!("{message}");
}

/// Which desktop/session are we on? A windowed app launched from a service or
/// agent context gets a non-interactive window station, and WebView2 then fails
/// with `E_ACCESSDENIED` before the first pixel. Logging this separates "the app
/// is broken" from "this process was started in the wrong context".
#[cfg(windows)]
fn desktop_context() -> String {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn ProcessIdToSessionId(pid: u32, session_id: *mut u32) -> i32;
        fn WTSGetActiveConsoleSessionId() -> u32;
        fn IsProcessInJob(process: *mut c_void, job: *mut c_void, result: *mut i32) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetProcessWindowStation() -> *mut c_void;
        fn GetUserObjectInformationW(
            handle: *mut c_void,
            index: i32,
            info: *mut c_void,
            len: u32,
            needed: *mut u32,
        ) -> i32;
    }

    let mut session = u32::MAX;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut session) };
    let console = unsafe { WTSGetActiveConsoleSessionId() };

    let mut in_job = 0i32;
    unsafe {
        IsProcessInJob(std::ptr::null_mut(), std::ptr::null_mut(), &mut in_job);
    }

    let mut station = String::from("?");
    let mut buffer = [0u16; 128];
    let mut needed = 0u32;
    unsafe {
        let handle = GetProcessWindowStation();
        if !handle.is_null()
            && GetUserObjectInformationW(
                handle,
                2, // UOI_NAME
                buffer.as_mut_ptr() as *mut c_void,
                (buffer.len() * 2) as u32,
                &mut needed,
            ) != 0
        {
            let len = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
            station = String::from_utf16_lossy(&buffer[..len]);
        }
    }

    format!("session={session} console={console} winsta={station} job={in_job}")
}

#[cfg(not(windows))]
fn desktop_context() -> String {
    "unix".to_string()
}

/// Newest machine snapshot, so the dashboard can paint before the first event.
#[tauri::command]
fn snapshot(state: State<'_, AppState>) -> Option<Snapshot> {
    state.core.lock().ok().and_then(|core| core.snapshot())
}

#[tauri::command]
fn settings(state: State<'_, AppState>) -> Result<Settings, String> {
    state
        .core
        .lock()
        .map(|core| core.settings())
        .map_err(|_| "core state poisoned".to_string())
}

/// Single entry point for every frontend command (`pty_open`, `pty_input`, ...).
#[tauri::command]
fn dispatch(state: State<'_, AppState>, command: CoreCommand) -> Result<(), String> {
    let core = state.core.lock().map_err(|_| "core state poisoned".to_string())?;
    core.dispatch(command).map_err(|err| err.to_string())
}

/// Validated write of the whole settings object, returns what actually applies.
#[tauri::command]
fn set_settings(state: State<'_, AppState>, settings: Settings) -> Result<Settings, String> {
    let core = state.core.lock().map_err(|_| "core state poisoned".to_string())?;
    core.apply_settings(settings).map_err(|err| err.to_string())
}

#[tauri::command]
fn net_probe(state: State<'_, AppState>) -> Vec<edex_proto::LatencyReport> {
    state
        .core
        .lock()
        .map(|core| core.probe_latency())
        .unwrap_or_default()
}

#[tauri::command]
fn net_location(state: State<'_, AppState>) -> Option<edex_proto::NetLocation> {
    state.core.lock().ok().and_then(|core| core.location())
}

#[tauri::command]
fn net_info(state: State<'_, AppState>) -> edex_proto::NetworkInfo {
    state
        .core
        .lock()
        .map(|core| core.network_info())
        .unwrap_or_default()
}

/// Base64 tail of a terminal's recent output; lets the UI repaint a shell whose
/// banner was printed before the webview finished subscribing.
#[tauri::command]
fn pty_replay(state: State<'_, AppState>, session: String) -> Result<String, String> {
    let core = state.core.lock().map_err(|_| "core state poisoned".to_string())?;
    core.pty_replay(&session).map_err(|err| err.to_string())
}

#[tauri::command]
fn save_settings(state: State<'_, AppState>) -> Result<(), String> {
    let core = state.core.lock().map_err(|_| "core state poisoned".to_string())?;
    core.save_settings().map_err(|err| err.to_string())
}

#[tauri::command]
fn core_info() -> serde_json::Value {
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "proto": edex_proto::PROTO_VERSION,
        "dataDir": paths::data_dir().display().to_string(),
    })
}

/// One directory for the file panel. `path: null` means the home directory.
#[tauri::command]
fn fs_list(state: State<'_, AppState>, path: Option<String>) -> Result<DirListing, String> {
    let core = state.core.lock().map_err(|_| "core state poisoned".to_string())?;
    core.list_dir(path.as_deref()).map_err(|err| err.to_string())
}

/// Head of a text file for the preview overlay.
#[tauri::command]
fn fs_read(path: String, max_bytes: Option<usize>) -> Result<String, String> {
    edex_core::fs::read_text(std::path::Path::new(&path), max_bytes.unwrap_or(96 * 1024))
        .map_err(|err| err.to_string())
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    edex_core::fs::open_external(std::path::Path::new(&path)).map_err(|err| err.to_string())
}

#[tauri::command]
fn net_connections(state: State<'_, AppState>, limit: Option<usize>) -> Result<Vec<ConnEntry>, String> {
    let core = state.core.lock().map_err(|_| "core state poisoned".to_string())?;
    Ok(core.connections(limit.unwrap_or(48)))
}

#[tauri::command]
fn home_dir(state: State<'_, AppState>) -> Result<String, String> {
    let core = state.core.lock().map_err(|_| "core state poisoned".to_string())?;
    Ok(core.home_dir())
}

fn main() {
    install_panic_hook();
    log_line(&format!(
        "\n=== eDEX boot pid={} user={:?}\\{:?} env_session={:?} {} exe={:?} cwd={:?}",
        std::process::id(),
        std::env::var("USERDOMAIN").ok(),
        std::env::var("USERNAME").ok(),
        std::env::var("SESSIONNAME").ok(),
        desktop_context(),
        std::env::current_exe().ok(),
        std::env::current_dir().ok()
    ));
    log_line(&format!(
        "env: APPDATA={:?} LOCALAPPDATA={:?} TEMP={:?}",
        std::env::var("APPDATA").ok(),
        std::env::var("LOCALAPPDATA").ok(),
        std::env::var("TEMP").ok()
    ));

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("EDEX_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    log_line("main: tracing initialised");

    let app = tauri::Builder::default()
        .setup(|app| {
            log_line("setup: enter");
            let settings = Core::load_settings();
            log_line(&format!(
                "setup: settings loaded (theme={}, fullscreen={}, cwd={})",
                settings.theme, settings.force_fullscreen, settings.cwd
            ));
            let core = Core::start(settings.clone())
                .map_err(|err| format!("core start failed: {err}"))?;
            log_line("setup: core started");
            core.notice(
                NoticeLevel::Info,
                format!("eDEX core v{} online", env!("CARGO_PKG_VERSION")),
            );

            let rx = core.subscribe();
            app.manage(AppState {
                core: Mutex::new(core),
            });
            log_line("setup: state managed");

            // Window creation lives here (and not only in tauri.conf.json) so a
            // failing WebView2 reports a context string instead of a bare
            // `os error 5` from deep inside the framework.
            let window = match app.get_webview_window("main") {
                Some(window) => window,
                None => {
                    let webview_dir = webview_data_dir();
                    log_line(&format!("setup: webview dir = {}", webview_dir.display()));

                    let built = tauri::WebviewWindowBuilder::new(
                        app,
                        "main",
                        tauri::WebviewUrl::default(),
                    )
                    .title("eDEX")
                    .inner_size(1280.0, 720.0)
                    .decorations(false)
                    .data_directory(webview_dir)
                    .build();

                    match built {
                        Ok(window) => window,
                        Err(err) => {
                            // A GUI process that dies before its window exists
                            // must not disappear silently: the user gets a
                            // dialog, the log gets the detail, and the process
                            // exits instead of panicking inside Tauri.
                            let message = format!(
                                "eDEX could not start its window.\n\n{err:?}\n\nLog: {}\n\nThis is usually the WebView2 runtime: reinstall it from\nhttps://go.microsoft.com/fwlink/p/?LinkId=2124703",
                                log_paths()
                                    .first()
                                    .map(|p| p.display().to_string())
                                    .unwrap_or_default()
                            );
                            log_line(&format!("setup: window build failed: {err:?}"));
                            show_error_dialog("eDEX — startup failed", &message);
                            std::process::exit(1);
                        }
                    }
                }
            };
            log_line("setup: window ready");

            let result = window.set_fullscreen(settings.force_fullscreen);
            log_line(&format!("setup: fullscreen ok={}", result.is_ok()));

            // One thread, one consumer: core event -> webview `edex://event`.
            let handle = app.handle().clone();
            std::thread::Builder::new()
                .name("edex-events".into())
                .spawn(move || {
                    while let Ok(event) = rx.recv() {
                        let payload = match serde_json::to_value(&event) {
                            Ok(payload) => payload,
                            Err(err) => {
                                tracing::warn!(%err, "dropping unserializable event");
                                continue;
                            }
                        };
                        if handle.emit("edex://event", payload).is_err() {
                            break;
                        }
                    }
                })
                .map_err(|err| format!("event bridge thread failed: {err}"))?;
            log_line("setup: event bridge running");

            tracing::info!("shell ready");
            log_line("setup: done");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            settings,
            dispatch,
            save_settings,
            set_settings,
            net_probe,
            net_location,
            net_info,
            pty_replay,
            core_info,

            fs_list,
            fs_read,
            open_path,
            net_connections,
            home_dir
        ])
        .build(tauri::generate_context!())
        .expect("failed to build the eDEX shell");

    app.run(|handle, event| {
        if let tauri::RunEvent::Exit = event {
            if let Some(state) = handle.try_state::<AppState>() {
                if let Ok(mut core) = state.core.lock() {
                    core.shutdown();
                }
            }
        }
    });
}
