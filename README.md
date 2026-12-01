# eDEX

**A ground-up rewrite of [eDEX-UI](https://github.com/GitSquared/edex-ui) with a Rust core.**

**English** · [简体中文](README.zh-CN.md) · [Architecture](docs/ARCHITECTURE.md) · [Lessons learned](docs/LESSONS.md)

[![License: GPL v3](https://img.shields.io/badge/license-GPLv3-blue.svg)](LICENSE)
[![Platform: Windows](https://img.shields.io/badge/platform-Windows%2010%2F11-0078d4.svg)](#requirements)
[![Core: Rust](https://img.shields.io/badge/core-Rust-dea584.svg)](crates/edex-core)
[![Shell: Tauri 2](https://img.shields.io/badge/shell-Tauri%202-24c8db.svg)](apps/desktop)

![eDEX](docs/ui-desktop.png)

The original is Electron 12, 762 npm packages and a `node-pty` native module that
needs `electron-rebuild` to exist. This rewrite keeps what made it good — the
themes, the fonts, the sounds, the keyboard layouts, the globe point cloud, the
whole visual language — and replaces everything underneath:

- **`edex-core`** is a plain Rust library: system sampler, ConPTY terminals, file
  system, socket table, connectivity probes, settings. No windowing, no async
  runtime, no Tauri. It runs the same whether a desktop window, a browser, or a
  test harness is driving it.
- **One protocol** (`edex-proto`) carries every command and event. The desktop
  shell speaks it over Tauri IPC, the localhost shell over a WebSocket, and the
  static demo fakes it. The UI does not know which one it is talking to.
- **Single 13.9 MB executable**, no Node, no npm, no `node_modules` at runtime.

---

## Features

**Terminal**
- Five tabs (`Ctrl+1..5`), each with its own ConPTY session, scrollback and cursor
- Proper resize, exit reporting, and 64 KiB of replayable output per session so a
  late-attaching window never shows a blank screen
- Full UTF-8, mouse reporting, bracketed paste via xterm.js

**System**
- Per-core CPU, frequency, load average; memory and swap; all mounted disks with
  usage bars; interface throughput; top processes by CPU
- Uptime, host, OS, architecture

**Files**
- Home/drives, breadcrumbs, type icons, filter box
- Preview text, PDFs (PDF.js) and media in place; "open with the system" on demand
- Right-click menu: preview / open with OS / copy path / copy name
- Fuzzy finder over the current directory (`Ctrl+P`)

**Network**
- Socket table from the OS, listening sockets first
- TCP-handshake latency and packet loss to three reachable targets
- Default gateway and DNS resolvers
- Public IP, city, region and ISP, drawn as a marker on the globe

**Interface**
- All 21 original themes, including their `injectCSS` **layout** variants
  (`-notype` hides the keyboard, `disrupted` shifts the shell, `typeleft` swaps
  panels …) — see [below](#themes-change-the-layout-too)
- All 19 original keyboard layouts, selectable, highlighting real key presses
- Audio cues, boot sequence, and a settings page (`Ctrl+Shift+S`) that validates
  and persists every value

---

## Screenshots

| `tron` | `tron-notype` | `navy-disrupted` |
|---|---|---|
| ![](docs/layout-tron.png) | ![](docs/layout-tron-notype.png) | ![](docs/layout-navy-disrupted.png) |

<details>
<summary>More: theme picker, fuzzy finder, a light theme</summary>

![theme picker](docs/ui-preview-themes.png)
![fuzzy finder](docs/ui-preview-finder.png)
![interstellar](docs/ui-preview-interstellar.png)

</details>

### Themes change the layout too

The 21 themes are the original files, and half of them carry an `injectCSS`
block that rearranges the interface rather than only recolouring it. Their
selectors were written for the Electron DOM, so this rewrite classifies the CSS
and maps it onto layout classes (`layout-hide-keyboard`, `layout-fs-full`,
`layout-disrupted` …) while the palette, fonts, terminal colours and globe
colours come from the same JSON. That is why `tron-notype` above has no
keyboard and a full-width file manager, and `navy-disrupted` shifts the shell.

Screenshots are captured from the served UI with `?theme=` and `?host=`
overrides, so no real machine name or user path is published with them.

---

## Install

### Prebuilt binaries

Grab one of these from the [Releases page](https://github.com/uiokyu/edex-next/releases):

| File | What it is |
|---|---|
| `eDEX_0.1.0_x64-setup.exe` | NSIS installer, 5.6 MB, Start-menu entry, per-user install |
| `edex-0.1.0-windows-x64.zip` | Portable, 6.7 MB, unzip and run `eDEX.exe` |

The portable build is genuinely portable: it writes `settings.json` and its
`webview2\` profile next to the executable, so it can live on a USB stick.

### Requirements

- Windows 10 1803+ or Windows 11 (x64)
- [WebView2 runtime](https://developer.microsoft.com/microsoft-edge/webview2/) —
  preinstalled on current Windows; the installer offers it if missing
- No admin rights, no Node, no Python

### Build from source

```bash
# prerequisites: Rust 1.85+, Node 20+
npm --prefix ui install
npm --prefix ui run build

cargo build --release -p edex-desktop
# → target/release/edex-desktop.exe   (double-click it)

# optional: Windows installer + portable package
npm --prefix apps/desktop install
npm --prefix apps/desktop run build      # → target/release/bundle/nsis/eDEX_<ver>_x64-setup.exe
pwsh -File scripts/make-portable.ps1     # → dist/edex-<ver>-windows-x64.zip
```

Run it from Explorer or a normal terminal. `Alt+F4` quits.

---

## Usage

| Shortcut | Action |
|---|---|
| `Ctrl+1` … `Ctrl+5` | switch terminal tab |
| `Ctrl+P` | fuzzy-find in the current directory |
| `Ctrl+Shift+S` | settings |
| `Ctrl+Shift+T` | theme picker |
| `Ctrl+Shift+K` | clear the terminal |
| `Ctrl+L` | file panel back to the home directory |
| `Esc` | close an overlay |
| click / double-click a file | preview / open with the OS |

### Configuration

Settings live in `%APPDATA%\edex\settings.json`, or next to the executable in
portable mode. Every field is also editable from the settings page, which
validates and clamps values before saving.

| Field | Meaning |
|---|---|
| `theme` | theme id, any file in `ui/public/assets/themes` |
| `keyboard` | keyboard layout id, any file in `ui/public/assets/kb_layouts` |
| `shell` | shell to spawn (`powershell.exe`, `cmd.exe`, `wsl.exe`, …) |
| `cwd` | working directory for new shells and the file panel |
| `termFontSize` | 8–40 |
| `sampleIntervalMs` | 250–10000 |
| `topProcesses` | 1–512 |
| `audio`, `bootIntro`, `forceFullscreen`, `kiosk` | booleans |

### Running without a window

The same core and UI can be served over HTTP for debugging or headless testing:

```bash
cargo run -p edex-serve --release -- --port 7333
# → http://127.0.0.1:7333   (no WebView2 involved)
```

This is how the screenshots and the theme-layout checks are produced. Flags:
`--port`, `--no-open`, `--dist <dir>`.

---

## Architecture

```
crates/edex-proto/     wire types shared by every frontend (serde)
crates/edex-core/      sampler, PTY, filesystem, sockets, connectivity, settings
apps/desktop/          Tauri 2 shell: window, IPC bridge, capabilities
  └─ src-tauri/        the crate the Tauri CLI builds and bundles
apps/serve/            HTTP + WebSocket shell, UI embedded in the binary
ui/                    Vite + TypeScript + xterm.js front end
vendor/infer/          one-line patch for a rustc ICE, explained in ARCHITECTURE
```

The core owns threads and state; frontends are thin. A frontend sends
`CoreCommand` (`pty_open`, `pty_input`, `pty_resize`, `pty_close`, `set_theme`,
…) and receives `CoreEvent` (`snapshot`, `pty_data`, `pty_exit`, `notice`).
`ui/src/bridge.ts` picks Tauri IPC, WebSocket or the offline demo at runtime.

Design notes, the old-module-to-new-module mapping and the Windows pitfalls that
cost real time are in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). The mistakes
made during this rewrite and the rules that came out of them are in
[docs/LESSONS.md](docs/LESSONS.md).

---

## Quality gates

```bash
cargo test --workspace        # 56 tests: parsers, PTY lifecycle, RPC, spawn policy
pwsh -File scripts/smoke.ps1  # launches the real release exe and checks it
```

The smoke test asserts three things that unit tests cannot: the window appears,
the log says setup finished without falling back to the dev server, and no child
process ever creates a visible console window.

Two regressions are locked down by tests rather than by discipline:

- `crates/edex-core/tests/spawn_policy.rs` fails if any file outside
  `process.rs` calls `Command::new` (a GUI binary must spawn with
  `CREATE_NO_WINDOW`, or Windows flashes a console window every few seconds).
- PTY sessions must be replayable: the core keeps a 64 KiB tail per session and
  the UI asks for it when it attached after the shell printed its banner.

---

## Status

Working and verified on Windows 11: everything listed under
[Features](#features).

Not there yet:

- per-connection GeoIP (only the public IP is located)
- window transparency / acrylic
- automatic updates, CI, MSI bundling
- Linux/macOS: the core is portable in principle and `edex-serve` runs anywhere a
  browser does, but only Windows has been tested

---

## Troubleshooting

**The window flashes and exits.**
Read `%APPDATA%\edex\desktop.log` (or `edex-desktop.log` next to the executable);
a message box also shows the error. The usual cause is a missing or broken
WebView2 runtime.

**The window shows a white page.**
A development `cargo build` without the embedded UI points at
`http://localhost:5173`. Use `cargo build --release -p edex-desktop`, or run the
Vite dev server alongside.

**Settings are not saved.**
If `%APPDATA%` is not writable, the app falls back to `settings.json` next to the
executable. Both locations are checked on start.

---

## Credits & License

A rewrite of [eDEX-UI](https://github.com/GitSquared/edex-ui) by **Gabriel
Saillard (GitSquared)**, GPL-3.0. The art assets in `ui/public/assets` (themes,
fonts, sounds, keyboard layouts, globe data) are carried over unchanged and stay
under their original authors' copyright. Everything else — the Rust core, the
Tauri shell, the TypeScript UI — is new code.

Because this is a derivative work the repository is **GPL-3.0-or-later**. See
[LICENSE](LICENSE).

Not affiliated with or endorsed by the original author.
