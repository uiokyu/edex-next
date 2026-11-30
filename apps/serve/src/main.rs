//! `edex-serve` — the same core and the same UI, delivered over localhost.
//!
//! Why this exists: Tauri needs WebView2, and on some machines the WebView2 host
//! refuses to start (`E_ACCESSDENIED` before the first pixel). The UI is plain
//! web code, so the cheapest way to keep the app usable there is to serve it:
//!
//! ```text
//! edex-serve --port 7333 --dist ui/dist      →  http://127.0.0.1:7333
//! ```
//!
//! The browser talks to the core over one WebSocket: JSON-RPC for commands
//! (`fs_list`, `pty_open`, …) and `CoreEvent`s pushed the other way. That is the
//! same `edex-proto` contract the Tauri shell uses, which is the whole point of
//! keeping the core UI-agnostic.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::mpsc::unbounded_channel;
use tower_http::services::ServeDir;

use edex_core::{paths, Core, Settings};
use edex_proto::CoreEvent;

#[derive(Clone)]
struct AppState {
    core: Arc<Core>,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("EDEX_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let mut port: u16 = 7333;
    let mut dist: Option<PathBuf> = std::env::var_os("EDEX_DIST").map(PathBuf::from);
    let mut open_browser = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" | "-p" => port = args.next().and_then(|v| v.parse().ok()).unwrap_or(port),
            "--dist" | "-d" => dist = args.next().map(PathBuf::from),
            "--open" | "-o" => open_browser = true,
            "--help" | "-h" => {
                println!("edex-serve [--port 7333] [--dist ui/dist] [--open]");
                return;
            }
            other => eprintln!("ignoring unknown argument {other}"),
        }
    }

    let dist = dist.or_else(default_dist).unwrap_or_else(|| PathBuf::from("ui/dist"));
    if !dist.join("index.html").is_file() {
        eprintln!(
            "warning: {} has no index.html — build the UI first (npm --prefix ui run build)",
            dist.display()
        );
    }

    let settings = Settings::load_or_default(&paths::settings_path());
    let core = match Core::start(settings) {
        Ok(core) => Arc::new(core),
        Err(err) => {
            eprintln!("eDEX core failed to start: {err}");
            std::process::exit(1);
        }
    };
    core.notice(edex_proto::NoticeLevel::Info, "core online (serve mode)");

    let state = AppState { core };

    let app = Router::new()
        .route("/ws", get(ws_handler))
        .route("/file", get(file_handler))
        .route("/api/info", get(info_handler))
        .fallback_service(ServeDir::new(&dist).append_index_html_on_directories(true))
        .with_state(state);

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("cannot bind {addr}: {err}");
            std::process::exit(1);
        }
    };

    let url = format!("http://127.0.0.1:{port}/");
    println!("eDEX serving {} on {url}", dist.display());
    if open_browser {
        open_url(&url);
    }

    if let Err(err) = axum::serve(listener, app).await {
        eprintln!("server stopped: {err}");
    }
}

/// Walks up from the executable and the working directory looking for a built UI.
fn default_dist() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("ui/dist"));
            candidates.push(dir.join("../../../ui/dist"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("ui/dist"));
        candidates.push(cwd.join("../../ui/dist"));
    }
    candidates.into_iter().find(|p| p.join("index.html").is_file())
}

fn open_url(url: &str) {
    #[cfg(windows)]
    let spawned = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
    #[cfg(target_os = "macos")]
    let spawned = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let spawned = std::process::Command::new("xdg-open").arg(url).spawn();

    if let Err(err) = spawned {
        eprintln!("could not open a browser automatically: {err}");
    }
}

// --------------------------------------------------------------------- http

async fn info_handler(State(state): State<AppState>) -> impl IntoResponse {
    axum::Json(json!({
        "name": "edex-serve",
        "version": env!("CARGO_PKG_VERSION"),
        "proto": edex_proto::PROTO_VERSION,
        "dataDir": paths::data_dir().display().to_string(),
        "root": state.core.home_dir(),
    }))
}

#[derive(Deserialize)]
struct FileQuery {
    path: String,
}

/// Local file access for the PDF reader and the media player. Browsers cannot
/// read `file://` URLs from an http origin, so the UI asks the core instead.
async fn file_handler(Query(query): Query<FileQuery>) -> Response {
    let path = Path::new(&query.path);
    match tokio::fs::read(path).await {
        Ok(bytes) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            (
                [
                    (header::CONTENT_TYPE, mime.as_ref().to_string()),
                    (header::CACHE_CONTROL, "no-store".to_string()),
                ],
                bytes,
            )
                .into_response()
        }
        Err(err) => (StatusCode::NOT_FOUND, err.to_string()).into_response(),
    }
}

// ------------------------------------------------------------------ socket

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| client(socket, state))
}

async fn client(socket: WebSocket, state: AppState) {
    let (mut sender, mut receiver) = socket.split();
    let (event_tx, mut event_rx) = unbounded_channel::<CoreEvent>();

    // The core publishes on a blocking channel; hand events to the async side.
    let events = state.core.subscribe();
    std::thread::spawn(move || {
        while let Ok(event) = events.recv() {
            if event_tx.send(event).is_err() {
                break;
            }
        }
    });

    loop {
        tokio::select! {
            event = event_rx.recv() => {
                match event {
                    Some(event) => {
                        if let Ok(text) = serde_json::to_string(&event) {
                            if sender.send(Message::Text(text.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    None => break,
                }
            }
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let reply = handle_rpc(&state.core, &text);
                        if sender.send(Message::Text(reply.into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(err)) => {
                        tracing::debug!(%err, "websocket receive error");
                        break;
                    }
                }
            }
        }
    }
}

#[derive(Deserialize)]
struct RpcRequest {
    #[serde(default)]
    id: Value,
    method: String,
    #[serde(default)]
    params: Value,
}

fn handle_rpc(core: &Core, raw: &str) -> String {
    let request: RpcRequest = match serde_json::from_str(raw) {
        Ok(request) => request,
        Err(err) => {
            return json!({ "id": Value::Null, "ok": false, "error": format!("bad request: {err}") })
                .to_string()
        }
    };

    match dispatch(core, &request.method, request.params) {
        Ok(result) => json!({ "id": request.id, "ok": true, "result": result }).to_string(),
        Err(err) => json!({ "id": request.id, "ok": false, "error": err }).to_string(),
    }
}

fn dispatch(core: &Core, method: &str, params: Value) -> Result<Value, String> {
    let as_error = |err: edex_core::CoreError| err.to_string();

    match method {
        "snapshot" => Ok(serde_json::to_value(core.snapshot()).map_err(|e| e.to_string())?),
        "settings" => Ok(serde_json::to_value(core.settings()).map_err(|e| e.to_string())?),
        "save_settings" => core.save_settings().map(|_| Value::Null).map_err(as_error),
        "core_info" => Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "proto": edex_proto::PROTO_VERSION,
            "dataDir": paths::data_dir().display().to_string(),
        })),
        "home_dir" => Ok(Value::String(core.home_dir())),
        "fs_list" => {
            #[derive(Deserialize, Default)]
            struct Params {
                #[serde(default)]
                path: Option<String>,
            }
            let params: Params = serde_json::from_value(params).map_err(|e| e.to_string())?;
            let listing = core.list_dir(params.path.as_deref()).map_err(as_error)?;
            Ok(serde_json::to_value(listing).map_err(|e| e.to_string())?)
        }
        "fs_read" => {
            #[derive(Deserialize)]
            struct Params {
                path: String,
                #[serde(default)]
                max_bytes: Option<usize>,
            }
            let params: Params = serde_json::from_value(params).map_err(|e| e.to_string())?;
            let text = edex_core::fs::read_text(
                Path::new(&params.path),
                params.max_bytes.unwrap_or(128 * 1024),
            )
            .map_err(as_error)?;
            Ok(Value::String(text))
        }
        "open_path" => {
            #[derive(Deserialize)]
            struct Params {
                path: String,
            }
            let params: Params = serde_json::from_value(params).map_err(|e| e.to_string())?;
            edex_core::fs::open_external(Path::new(&params.path))
                .map(|_| Value::Null)
                .map_err(as_error)
        }
        "net_connections" => {
            #[derive(Deserialize, Default)]
            struct Params {
                #[serde(default)]
                limit: Option<usize>,
            }
            let params: Params = serde_json::from_value(params).unwrap_or_default();
            let rows = core.connections(params.limit.unwrap_or(48));
            Ok(serde_json::to_value(rows).map_err(|e| e.to_string())?)
        }
        "pty_open" => {
            #[derive(Deserialize)]
            struct Params {
                session: String,
                #[serde(default)]
                shell: Option<String>,
                #[serde(default)]
                cwd: Option<String>,
                cols: u16,
                rows: u16,
            }
            let params: Params = serde_json::from_value(params).map_err(|e| e.to_string())?;
            core.dispatch(edex_proto::CoreCommand::PtyOpen {
                session: params.session,
                shell: params.shell,
                cwd: params.cwd,
                cols: params.cols,
                rows: params.rows,
            })
            .map(|_| Value::Null)
            .map_err(as_error)
        }
        "pty_input" => {
            #[derive(Deserialize)]
            struct Params {
                session: String,
                data: String,
            }
            let params: Params = serde_json::from_value(params).map_err(|e| e.to_string())?;
            core.dispatch(edex_proto::CoreCommand::PtyInput {
                session: params.session,
                data: params.data,
            })
            .map(|_| Value::Null)
            .map_err(as_error)
        }
        "pty_resize" => {
            #[derive(Deserialize)]
            struct Params {
                session: String,
                cols: u16,
                rows: u16,
            }
            let params: Params = serde_json::from_value(params).map_err(|e| e.to_string())?;
            core.dispatch(edex_proto::CoreCommand::PtyResize {
                session: params.session,
                cols: params.cols,
                rows: params.rows,
            })
            .map(|_| Value::Null)
            .map_err(as_error)
        }
        "pty_close" => {
            #[derive(Deserialize)]
            struct Params {
                session: String,
            }
            let params: Params = serde_json::from_value(params).map_err(|e| e.to_string())?;
            core.dispatch(edex_proto::CoreCommand::PtyClose {
                session: params.session,
            })
            .map(|_| Value::Null)
            .map_err(as_error)
        }
        "set_theme" => {
            #[derive(Deserialize)]
            struct Params {
                id: String,
            }
            let params: Params = serde_json::from_value(params).map_err(|e| e.to_string())?;
            core.set_theme(&params.id);
            Ok(Value::Null)
        }
        other => Err(format!("unknown method `{other}`")),
    }
}
