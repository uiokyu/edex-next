# eDEX — Rust core rewrite

A ground-up rewrite of [eDEX-UI](https://github.com/GitSquared/edex-ui) 2.2.8 with a
**Rust kernel** and a **Tauri 2 / WebView2 shell**, keeping the original art
assets (themes, fonts, sounds, terminal look) instead of re-drawing them.

The old app is Electron 12 + 762 npm packages + a `node-pty` native module that
needed `electron-rebuild` to exist. None of that survives here: the domain logic
is a plain Rust library with no windowing dependency, and the UI is a static
bundle.

```
edex-next/
├── crates/edex-proto/     # wire types shared by core and any frontend
├── crates/edex-core/      # sampler, PTY manager, settings, shell env  (no Tauri!)
├── apps/desktop/          # thin Tauri shell: window + invoke + event bridge
├── ui/                    # Vite + TypeScript + xterm.js front end
├── vendor/infer/          # one-line patch, see docs/ARCHITECTURE.md
└── docs/ARCHITECTURE.md   # design, module mapping, porting plan
```

## Status

| Piece | State |
|---|---|
| `edex-proto` (snapshot / event / command types) | working, unit-tested |
| `edex-core` sampler (CPU, mem, disks, net, processes, uptime) | working, tested |
| `edex-core` PTY manager (ConPTY, resize, write, reaping) | working, tested |
| Settings load/save with old-file compatibility | working, tested |
| Login-shell environment capture (`shell-env` replacement) | working, tested |
| Tauri shell (window, commands, event bridge) | **builds** — `cargo build -p edex-desktop` (16.3 MB dev binary) |
| UI shell (themes, live dashboard, xterm terminal, browser demo) | builds (`tsc` + `vite`); headless screenshots in `docs/` |

29 tests across the workspace, all green (`cargo test --workspace`).

One workaround is baked into the tree: the Rust toolchain installed here (1.100.0)
ICEs on `infer` 0.22, so that crate is vendored with a one-line change. Details and
removal instructions live in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).


## Quick start

```bash
# core: no webview, no node, no Electron
cargo test --workspace

# UI in a plain browser, with demo data (no Rust build needed)
cd ui && npm install && npm run dev     # http://localhost:5173

# full desktop app, dev mode (debug builds load the Vite dev server)
cd ui && npm run dev                    # terminal 1
cargo run -p edex-desktop               # terminal 2

# full desktop app, self-contained binary (uses ui/dist, no dev server)
npm --prefix ui run build
cargo build --release -p edex-desktop
```

Prerequisites: Rust 1.85+, Node 20+, WebView2 runtime (preinstalled on Windows
10 1803+ / Windows 11).

The window is borderless and starts fullscreen (`forceFullscreen` in
`%APPDATA%\edex\settings.json`); `Alt+F4` closes it. The `?theme=<id>` query
parameter previews any of the 21 themes in browser mode.

## Screenshots

Headless renders of the current slice (demo data, real themes and fonts):

![tron theme](docs/ui-preview.png)

![interstellar theme](docs/ui-preview-interstellar.png)


## Design in one paragraph

`edex-core` owns everything that touches the machine — a 1 Hz sampler thread, one
reader thread + one reaper thread per PTY, settings on disk — and publishes
`CoreEvent`s on a fan-out bus. `edex-proto` defines those events plus the
`CoreCommand` set. The Tauri shell is allowed to be dumb: it holds the core,
forwards events to the webview as `edex://event`, and maps `dispatch(command)`
onto `Core::dispatch`. Because the core has no Tauri, windowing or async-runtime
dependency, it can also be compiled into a headless `edexd` later — that is the
"kernel" half of the promise.

## License

GPL-3.0-or-later, inherited from eDEX-UI. Art assets (`ui/public/assets`) are
from the original project and keep their original authors' copyright.
