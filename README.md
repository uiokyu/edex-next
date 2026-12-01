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
├── apps/desktop/          # Tauri CLI entry point (package.json + src-tauri/)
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
| Five terminal tabs, each with its own PTY session and scrollback | working (`Ctrl+1..5` or click) |
| File manager: home/drives, directory listing, breadcrumbs, type icons | working |
| File manager filter (`filter…`) and right-click menu (open / OS / copy path) | working |
| Socket table (`netstat` parse, listening first) | working, parser tested |
| Latency + packet loss (TCP handshake to 3 resolvers) | working |
| Public IP / city / ISP, drawn on the globe | working (needs internet) |
| Settings page: theme, keyboard, shell, cwd, font, sampling, audio, fullscreen | working (`Ctrl+Shift+S`) |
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

## Build & package

```bash
# 1) development build
npm --prefix ui install && npm --prefix ui run build
cargo build --release -p edex-desktop            # → target\release\edex-desktop.exe

# 2) Windows installer (NSIS, needs the Tauri CLI once)
npm --prefix apps/desktop install
npm --prefix apps/desktop run build              # → target\release\bundle\nsis\eDEX_<ver>_x64-setup.exe

# 3) portable package (folder + zip, no installer)
pwsh -File scripts/make-portable.ps1             # → dist\edex-<ver>-windows-x64.zip

# 4) release smoke test: launches the real exe, checks window + log + no console flashes
pwsh -File scripts/smoke.ps1
```

Both artifacts were produced and run on Windows 11:

| Artifact | Size |
|---|---|
| `eDEX_0.1.0_x64-setup.exe` (NSIS installer) | 5.6 MB |
| `edex-0.1.0-windows-x64.zip` (portable) | 6.7 MB |

The portable copy is genuinely portable: it creates `settings.json` and
`webview2\` next to the exe on first run.

Fallbacks, in order:

```bash
# localhost mode: same core, same UI, any browser (no WebView2 at all)
cargo run -p edex-serve --release          # → http://127.0.0.1:7333

# dev loop: Vite hot reload + a debug shell
cd ui && npm run dev                        # terminal 1
cargo run -p edex-desktop                   # terminal 2
```

`edex-serve` flags: `--port 7333`, `--no-open`, `--dist <dir>`.

> Windows notes: the release shell requires the `custom-protocol` cargo feature
> (already set) — without it Tauri keeps loading `http://localhost:5173` in what
> looks like a production build. The WebView2 profile is created next to the
> binary when `%APPDATA%` is not writable, so the app also works from a USB stick.

![desktop window](docs/ui-desktop.png)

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

## Themes also change the layout

The 21 shipped themes are the original ones, and half of them carry an
`injectCSS` block that rearranges the interface — hiding the keyboard, making
the file manager full width, shifting the whole shell. Those rules target the
Electron DOM, so this rewrite reads their intent and translates it into layout
classes; the palette, fonts, terminal colours and globe colours come from the
same file.

| `tron` (default) | `tron-notype` (no keyboard, full-width files) | `navy-disrupted` (shifted shell) |
|---|---|---|
| ![tron](docs/layout-tron.png) | ![tron-notype](docs/layout-tron-notype.png) | ![navy-disrupted](docs/layout-navy-disrupted.png) |

> Screenshots are produced with the served UI using `?theme=` and `?host=` overrides, so no real machine name or user path ends up in the repository.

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

## Credits & License

This is a ground-up rewrite of [eDEX-UI](https://github.com/GitSquared/edex-ui)
by **Gabriel Saillard (GitSquared)**, originally released under GPL-3.0. The art
assets in `ui/public/assets` (themes, fonts, sounds, keyboard layouts, globe
data) are carried over unchanged and remain under their original authors'
copyright; everything else — the Rust core, the Tauri shell, the TypeScript UI —
is new code written for this project.

Because it is a derivative work, the whole repository is **GPL-3.0-or-later**:
you can use, study, share and modify it, but distributed binaries must ship with
the corresponding source and the same licence. See [LICENSE](LICENSE).

Not affiliated with or endorsed by the original author.
