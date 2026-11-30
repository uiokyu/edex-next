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
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use include_dir::{include_dir, Dir};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::mpsc::unbounded_channel;
use tower_http::services::ServeDir;

use edex_core::{paths, Core, Settings};
use edex_proto::CoreEvent;

/// The built UI is baked into the binary so `edex-serve.exe` is a single file
/// that runs from anywhere. `--dist` switches back to reading a folder (dev).
static EMBEDDED_UI: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../../ui/dist");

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
    let mut open_browser = true;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" | "-p" => port = args.next().and_then(|v| v.parse().ok()).unwrap_or(port),
            "--dist" | "-d" => dist = args.next().map(PathBuf::from),
            "--open" | "-o" => open_browser = true,
            "--no-open" => open_browser = false,
            "--help" | "-h" => {
                println!("edex-serve [--port 7333] [--dist ui/dist] [--no-open]");
                return;
            }
            other => eprintln!("ignoring unknown argument {other}"),
        }
    }

    // Embedded UI by default: one file, runs from anywhere. `--dist` is for
    // development, where the freshly built folder should win.
    let disk_ui = dist.filter(|path| path.join("index.html").is_file());
    if let Some(path) = disk_ui.as_ref() {
        println!("serving UI from {}", canonical(path).display());
    } else {
        println!("serving UI embedded in this binary");
    }

    let settings = Core::load_settings();
    let core = match Core::start(settings) {
        Ok(core) => Arc::new(core),
        Err(err) => {
            eprintln!("eDEX core failed to start: {err}");
            std::process::exit(1);
        }
    };
    core.notice(edex_proto::NoticeLevel::Info, "core online (serve mode)");

    let state = AppState {
        core: Arc::clone(&core),
    };

    let app = Router::new()
        .route("/ws", get(ws_handler))
        .route("/file", get(file_handler))
        .route("/api/info", get(info_handler))
        .with_state(state);

    let app = match disk_ui {
        Some(dir) => app.fallback_service(ServeDir::new(dir).append_index_html_on_directories(true)),
        None => app.fallback(embedded_ui),
    };

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let url = format!("http://127.0.0.1:{port}/");
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {
            // Starting a second copy is a normal thing to do (double-click twice).
            // Open the instance that is already there instead of vanishing.
            println!("eDEX is already running on {url}");
            if open_browser {
                if let Err(open_err) = open_url(&url) {
                    eprintln!("could not open a browser: {open_err}");
                    println!("open {url} manually");
                }
            }
            return;
        }
        Err(err) => {
            eprintln!("cannot bind {addr}: {err}");
            eprintln!("is another program using that port? try --port 7334");
            std::process::exit(1);
        }
    };

    println!("eDEX ready on {url}");
    if open_browser {
        match open_url(&url) {
            Ok(()) => {}
            Err(err) => {
                eprintln!("could not open a browser automatically: {err}");
                println!("open {url} manually");
            }
        }
    }

    // Ctrl+C must close the PTYs: on Windows a ConPTY child outlives its parent
    // otherwise, leaving PowerShell processes behind on every restart.
    tokio::select! {
        result = axum::serve(listener, app) => {
            if let Err(err) = result {
                eprintln!("server stopped: {err}");
            }
        }
        _ = tokio::signal::ctrl_c() => {
            println!("\nshutting down…");
            core.shutdown();
        }
    }
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// Serves the UI baked into the binary. Only extension-less paths fall back to
/// index.html — a missing `assets/foo.js` must be a 404, not an HTML document
/// with a JavaScript content type.
async fn embedded_ui(uri: Uri) -> Response {
    let requested = uri.path().trim_start_matches('/');
    let path = if requested.is_empty() {
        "index.html"
    } else {
        requested
    };

    let fallback = if Path::new(path).extension().is_none() {
        EMBEDDED_UI.get_file("index.html")
    } else {
        None
    };
    let file = EMBEDDED_UI.get_file(path).or(fallback);

    match file {
        Some(file) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            (
                [
                    (header::CONTENT_TYPE, mime.as_ref().to_string()),
                    (header::CACHE_CONTROL, "no-cache".to_string()),
                ],
                axum::body::Body::from(file.contents()),
            )
                .into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            "this build has no embedded UI — rebuild with `npm --prefix ui run build` first",
        )
            .into_response(),
    }
}

/// Opens the default browser.
///
/// `ShellExecuteW` is the canonical way, but it can report success and do
/// nothing when the shell's association plumbing is unhappy (this machine does
/// exactly that: code 42, no browser). So the primary path reads the registered
/// `http` handler from the registry and launches it directly; `ShellExecuteW`
/// stays as a fallback for anything unusual.
fn open_url(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        if let Err(registry_err) = launch_registered_browser(url) {
            tracing::debug!(%registry_err, "registry launch failed, falling back to ShellExecuteW");
            shell_execute(url)?;
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        edex_core::process::hidden_command("open")
            .arg(url)
            .status()
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        edex_core::process::hidden_command("xdg-open")
            .arg(url)
            .status()
            .map(|_| ())
            .map_err(|err| err.to_string())
    }
}

#[cfg(windows)]
fn launch_registered_browser(url: &str) -> Result<(), String> {
    use winreg::enums::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER};
    use winreg::RegKey;

    let user = RegKey::predef(HKEY_CURRENT_USER);
    let choice = user
        .open_subkey(
            r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\http\UserChoice",
        )
        .map_err(|err| format!("no http association: {err}"))?;
    let prog_id: String = choice
        .get_value("ProgId")
        .map_err(|err| format!("no ProgId: {err}"))?;

    let classes = RegKey::predef(HKEY_CLASSES_ROOT);
    let command_key = classes
        .open_subkey(format!(r"{prog_id}\shell\open\command"))
        .map_err(|err| format!("no command for {prog_id}: {err}"))?;
    let template: String = command_key
        .get_value("")
        .map_err(|err| format!("no command line: {err}"))?;

    // `"C:\...\msedge.exe" --single-argument %1`
    let (program, args) =
        split_command_line(&template).ok_or_else(|| format!("cannot parse `{template}`"))?;
    if program.is_empty() {
        return Err("empty browser command".to_string());
    }

    // Run the executable directly. Going through `cmd /C "<whole line>"` breaks
    // on the quoting — cmd treats the quoted exe plus its arguments as one
    // program name — which is exactly why "no browser opened" happened.
    let args: Vec<String> = args
        .iter()
        .map(|arg| arg.replace("%1", url).replace("%L", url))
        .collect();

    tracing::info!(program = %program, "launching browser");
    let mut child = edex_core::process::hidden_command(&program)
        .args(&args)
        .spawn()
        .map_err(|err| format!("could not start {program}: {err}"))?;

    // The launcher may hand the URL to an already-running browser and exit 0.
    // A non-zero exit within a second means it never got there (locked-down
    // profile, broken install), and the user deserves the URL on screen rather
    // than a silent console.
    std::thread::sleep(std::time::Duration::from_millis(900));
    match child.try_wait() {
        Ok(Some(status)) if !status.success() => Err(format!(
            "{program} exited immediately with {status} — open {url} manually"
        )),
        Ok(_) => Ok(()),
        Err(err) => Err(format!("could not check the browser process: {err}")),
    }
}

/// Splits a registry command template into program + arguments, honouring
/// double quotes around either. Good enough for browser command lines.
#[cfg(windows)]
fn split_command_line(template: &str) -> Option<(String, Vec<String>)> {
    let mut rest = template.trim();
    let program = if let Some(stripped) = rest.strip_prefix('"') {
        let end = stripped.find('"')?;
        let program = stripped[..end].to_string();
        rest = stripped[end + 1..].trim_start();
        program
    } else {
        let (program, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        rest = tail.trim_start();
        program.to_string()
    };

    let mut args = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for ch in rest.chars() {
        match ch {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }

    Some((program, args))
}

#[cfg(windows)]
fn shell_execute(url: &str) -> Result<(), String> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: *mut c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> *mut c_void;
    }

    fn wide(value: &str) -> Vec<u16> {
        std::ffi::OsStr::new(value)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    let operation = wide("open");
    let file = wide(url);
    // 1 = SW_SHOWNORMAL. The return value is a HINSTANCE-style code where
    // anything <= 32 means failure.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    let code = result as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW returned {code}"))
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
///
/// Streams instead of slurping (a 4 GB video used to be read into RAM) and
/// implements `Range` so `<video>` can seek.
async fn file_handler(Query(query): Query<FileQuery>, headers: HeaderMap) -> Response {
    use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
    use tokio_util::io::ReaderStream;

    let path = Path::new(&query.path);
    let meta = match tokio::fs::metadata(path).await {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => return (StatusCode::BAD_REQUEST, "not a regular file").into_response(),
        Err(err) => return (StatusCode::NOT_FOUND, err.to_string()).into_response(),
    };

    let total = meta.len();
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| parse_range(value, total));

    let mut file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(err) => return (StatusCode::NOT_FOUND, err.to_string()).into_response(),
    };

    let (status, start, length) = match range {
        Some((start, end)) => (StatusCode::PARTIAL_CONTENT, start, end - start + 1),
        None => (StatusCode::OK, 0, total),
    };

    if start > 0 && file.seek(SeekFrom::Start(start)).await.is_err() {
        return (StatusCode::INTERNAL_SERVER_ERROR, "seek failed").into_response();
    }

    let mut response = axum::body::Body::from_stream(ReaderStream::new(file.take(length)))
        .into_response();
    let response_headers = response.headers_mut();
    response_headers.insert(
        header::CONTENT_TYPE,
        mime.as_ref().parse().unwrap_or_else(|_| "application/octet-stream".parse().unwrap()),
    );
    response_headers.insert(header::ACCEPT_RANGES, "bytes".parse().unwrap());
    response_headers.insert(
        header::CONTENT_LENGTH,
        length.to_string().parse().unwrap(),
    );
    if status == StatusCode::PARTIAL_CONTENT {
        response_headers.insert(
            header::CONTENT_RANGE,
            format!("bytes {start}-{}/{total}", start + length - 1)
                .parse()
                .unwrap(),
        );
    }
    *response.status_mut() = status;
    response
}

/// `bytes=0-1023` / `bytes=2048-` — enough for media seeking. Multi-range
/// requests are ignored (we answer with the whole file), which browsers tolerate.
fn parse_range(value: &str, total: u64) -> Option<(u64, u64)> {
    let spec = value.trim().strip_prefix("bytes=")?;
    let (start, end) = spec.split_once('-')?;
    let start: u64 = start.trim().parse().ok()?;
    let end: u64 = match end.trim() {
        "" => total.saturating_sub(1),
        value => value.parse().ok()?,
    };
    if total == 0 || start > end || start >= total {
        return None;
    }
    Some((start, end.min(total - 1)))
}

// ------------------------------------------------------------------ socket

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| client(socket, state))
}

async fn client(socket: WebSocket, state: AppState) {
    tracing::debug!("ws client connected");
    let (mut sender, mut receiver) = socket.split();
    let (event_tx, mut event_rx) = unbounded_channel::<CoreEvent>();

    // The core publishes on a blocking channel; hand events to the async side.
    // The stop channel matters: without it the forwarding thread would sit in
    // `recv()` forever after the page closes (one leaked thread per reload).
    let (stop_tx, stop_rx) = crossbeam_channel::bounded::<()>(1);
    let events = state.core.subscribe();
    std::thread::spawn(move || loop {
        crossbeam_channel::select! {
            recv(events) -> message => match message {
                Ok(event) => {
                    if event_tx.send(event).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            },
            recv(stop_rx) -> _ => break,
        }
    });

    loop {
        tokio::select! {
            event = event_rx.recv() => {
                match event {
                    Some(event) => {
                        if let Ok(text) = serde_json::to_string(&event) {
                            tracing::debug!(len = text.len(), "sending event");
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
                        // Every RPC touches sysinfo / the filesystem / netstat and
                        // can take milliseconds; keep it off the async worker.
                        let core = Arc::clone(&state.core);
                        let reply = match tokio::task::spawn_blocking(move || handle_rpc(&core, &text)).await {
                            Ok(reply) => reply,
                            Err(err) => json!({
                                "id": Value::Null,
                                "ok": false,
                                "error": format!("rpc worker failed: {err}")
                            })
                            .to_string(),
                        };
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

    // Tell the forwarding thread to leave; otherwise it lives until the next
    // event happens to arrive and fails to send.
    let _ = stop_tx.send(());
    tracing::debug!("ws client gone");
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

    tracing::debug!(method = %request.method, "rpc");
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
        "net_probe" => {
            let reports = core.probe_latency();
            Ok(serde_json::to_value(reports).map_err(|e| e.to_string())?)
        }
        "net_location" => {
            Ok(serde_json::to_value(core.location()).map_err(|e| e.to_string())?)
        }
        "net_info" => Ok(serde_json::to_value(core.network_info()).map_err(|e| e.to_string())?),
        "pty_replay" => {
            #[derive(Deserialize)]
            struct Params {
                session: String,
            }
            let params: Params = serde_json::from_value(params).map_err(|e| e.to_string())?;
            Ok(Value::String(core.pty_replay(&params.session).map_err(as_error)?))
        }
        "set_settings" => {
            #[derive(Deserialize)]
            struct Params {
                settings: Settings,
            }
            let params: Params = serde_json::from_value(params).map_err(|e| e.to_string())?;
            let applied = core.apply_settings(params.settings).map_err(as_error)?;
            Ok(serde_json::to_value(applied).map_err(|e| e.to_string())?)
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

#[cfg(test)]
mod tests {
    use super::parse_range;

    #[test]
    fn range_bounds() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=999-999", 1000), Some((999, 999)));
    }

    #[test]
    fn range_clamps_and_rejects() {
        // A server may clamp an over-long end instead of failing the request.
        assert_eq!(parse_range("bytes=0-5000", 1000), Some((0, 999)));
        assert_eq!(parse_range("bytes=1000-1200", 1000), None);
        assert_eq!(parse_range("bytes=50-10", 1000), None);
        assert_eq!(parse_range("items=0-10", 1000), None);
        assert_eq!(parse_range("bytes=", 1000), None);
        assert_eq!(parse_range("bytes=0-", 0), None);
    }
}
