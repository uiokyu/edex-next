#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Thin Tauri shell.
//!
//! Everything interesting lives in `edex-core`; this crate only owns a window,
//! a handful of `invoke` handlers and the event bridge that forwards core
//! events to the webview. Keeping the shell thin is what allows a daemon or a
//! future native renderer to replace it without touching domain code.

use std::sync::Mutex;

use edex_core::{paths, Core, Settings};
use edex_proto::{ConnEntry, CoreCommand, DirListing, NoticeLevel, Snapshot};
use tauri::{Emitter, Manager, State};

pub struct AppState {
    core: Mutex<Core>,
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
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("EDEX_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let app = tauri::Builder::default()
        .setup(|app| {
            let settings = Settings::load_or_default(&paths::settings_path());
            let core = Core::start(settings.clone())
                .map_err(|err| format!("core start failed: {err}"))?;
            core.notice(
                NoticeLevel::Info,
                format!("eDEX core v{} online", env!("CARGO_PKG_VERSION")),
            );

            let rx = core.subscribe();
            app.manage(AppState {
                core: Mutex::new(core),
            });

            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_fullscreen(settings.force_fullscreen);
            }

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

            tracing::info!("shell ready");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            settings,
            dispatch,
            save_settings,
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
