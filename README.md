# eDEX — Rust core rewrite

A ground-up rewrite of [eDEX-UI](https://github.com/GitSquared/edex-ui) 2.2.8 with a
**Rust kernel** and a **Tauri 2 / WebView2 shell**, keeping the original art
assets (themes, fonts, sounds, keyboard layouts, globe point cloud) instead of
re-drawing them.

The old app was Electron 12 + 762 npm packages + a `node-pty` native module that
needed `electron-rebuild` to exist. None of that survives here: the domain logic
is a plain Rust library with no windowing dependency, and the UI is a static
bundle.

```
edex-next/
├── crates/edex-proto/     # wire types shared by core and any frontend
├── crates/edex-core/      # sampler, PTY, filesystem, sockets, settings  (no Tauri!)
├── apps/desktop/          # thin Tauri shell: window + invoke + event bridge
├── apps/serve/            # localhost mode: HTTP + WebSocket, same core and UI
├── ui/                    # Vite + TypeScript + xterm.js front end
├── vendor/infer/          # one-line patch, see docs/ARCHITECTURE.md
└── docs/ARCHITECTURE.md   # design, module mapping, toolchain notes
```

## What works

| Piece | State |
|---|---|
| Sampler: CPU (per-core), memory, swap, disks, interfaces + IPs, processes, uptime | working, tested |
| PTY terminal (ConPTY, resize, write, reap) wired to xterm.js | working, tested against a real shell |
| File manager: home/drives, directory listing, breadcrumbs, type icons | working |
| Socket table (`netstat` parse, listening first) | working, parser tested |
| On-screen keyboard from the original `kb_layouts` JSON | working (en-US), highlights real key presses |
| Dot globe from the original `grid.json` point cloud | working, canvas renderer |
| PDF reader (PDF.js), media player, text preview | working, via the asset protocol |
| Fuzzy finder (`Ctrl+P`), theme picker (`Ctrl+Shift+T`), 21 themes | working |
| Audio cues (13 original wav files) | working |
| Settings persisted to `%APPDATA%\edex\settings.json` | working, tested |

**40 Rust tests** across the workspace, all green (`cargo test --workspace`).
`cargo build -p edex-desktop` produces a 17 MB dev binary; the UI builds with
`tsc --noEmit && vite build` (≈650 KB JS, 16 KB CSS, PDF.js worker in a separate
chunk).

One workaround is baked into the tree: the Rust toolchain installed here (1.100.0)
ICEs on `infer` 0.22, so that crate is vendored with a one-line change. Details and
removal instructions live in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Quick start

Two ways to run the same core and the same UI:

```bash
# 1) localhost mode — one binary, no WebView2 needed
cargo run -p edex-serve --release -- --port 7333     # opens the browser
#   …or just double-click target\release\edex-serve.exe (10.7 MB, UI embedded)

# 2) desktop window (Tauri + WebView2)
cd ui && npm run dev                                 # terminal 1 (debug builds)
cargo run -p edex-desktop                            # terminal 2
```

`edex-serve` flags: `--port 7333`, `--no-open`, `--dist <dir>` (serve a dev build
from disk instead of the embedded copy). On first run it writes
`%APPDATA%\edex\settings.json` so there is something to edit.

The desktop build in `target/release/edex-desktop.exe` embeds the UI and needs
no dev server. Prerequisites: Rust 1.85+, Node 20+, and for the desktop shell a
WebView2 runtime.

![live data through edex-serve](docs/ui-live.png)

The window is borderless and starts fullscreen (`forceFullscreen` in
`%APPDATA%\edex\settings.json`); `Alt+F4` closes it.

> Launch note: start the binary from a normal terminal or Explorer. A process
> started inside a locked-down agent/CI sandbox may fail before any app code runs,
> with `Failed to setup app: ... (os error 5)` — WebView2 cannot create its
> environment there. That is the sandbox denying writes, not an application bug.

### Troubleshooting: the desktop window never appears

The shell writes a log with a full panic backtrace before it dies:

```
%APPDATA%\edex\desktop.log        (or edex-desktop.log next to the exe)
```

Current status on this machine: a **stock `tauri` hello-world fails the same
way** (`E_ACCESSDENIED` while creating the WebView2 environment), from a normal
interactive session, with no job object, AppContainer token, AppLocker, WDAC or
Defender ASR rules involved — while a tao-only window opens fine and the WebView2
runtime (159.0.4402.13) is installed and used by other apps. That puts the
failure outside this application's code; see
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) §9 for the evidence.

**Use `edex-serve` instead** — that is exactly why it exists. It runs the same
core and serves the same UI on `http://127.0.0.1:7333`, with a WebSocket carrying
the `edex-proto` contract instead of Tauri IPC. Real terminals, real files, real
sockets; no WebView2 involved.

## Keys

| Shortcut | Action |
|---|---|
| `Ctrl+P` | fuzzy-find in the current directory |
| `Ctrl+Shift+T` | theme picker (21 themes, applies live) |
| `Ctrl+Shift+K` | clear the terminal |
| `Ctrl+L` | jump the file panel to home |
| `Esc` | close an overlay |
| click / double-click a file | preview (text, PDF, media) / open with the OS |

## Screenshots

Browser build with demo data; real themes, fonts and globe data.

![tron theme](docs/ui-preview.png)

![theme picker](docs/ui-preview-themes.png)

![fuzzy finder](docs/ui-preview-finder.png)

![interstellar theme](docs/ui-preview-interstellar.png)

## License

GPL-3.0-or-later, inherited from eDEX-UI. Art assets (`ui/public/assets`) are
from the original project and keep their original authors' copyright.
