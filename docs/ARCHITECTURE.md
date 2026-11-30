# eDEX rewrite — architecture and porting plan

## 1. Why this shape

The original is ~5 600 lines of JavaScript, of which the visually defining part
is **CSS and JSON, not images**:

| Asset | Volume |
|---|---|
| CSS suite | 2 033 lines across 20 files |
| Themes | 21 JSON files (`colors` / `cssvars` / `terminal` / `globe`) |
| Fonts | 4 woff2 (United Sans Light/Medium, Fira Mono/Code) |
| Audio | 13 wav cues |
| File-icon table | 3.2 MB JSON + 149 KB matcher |
| Globe | 1 MB modified three.js scene + 939 KB point cloud |

Re-drawing that in a native Rust GUI (`egui`, `iced`, `slint`) throws away the
only thing that makes eDEX look like eDEX, and re-implements a terminal emulator
on top. So the split is: **Rust where the OS work is, webview where the art is.**

Rejected alternatives:

| Option | Why not |
|---|---|
| Modern Electron (electron-vite + TS) | keeps the 200–400 MB runtime and the `node-pty` rebuild story; solves nothing that motivated the rewrite |
| Full native Rust UI (wgpu/iced) | 6+ months, loses CSS themes and xterm.js, must re-derive terminal emulation (`alacritty_terminal` + renderer) |
| Keep Node for the core, Rust only for a helper | keeps two runtimes; no benefit over Tauri |

## 2. Layers

```
┌──────────────────────────────────────────────────────────────┐
│ ui/                Vite + TS + xterm.js + (later) three.js   │  no OS access
│                    themes/fonts/audio served as static files │
└───────────────▲──────────────────────────────┬───────────────┘
                │ edex://event (JSON)          │ invoke("dispatch", CoreCommand)
┌───────────────┴──────────────────────────────▼───────────────┐
│ apps/desktop       Tauri 2 shell: window, kiosk mode,        │  ~300 LOC
│                    event forwarder thread                    │
└───────────────▲──────────────────────────────┬───────────────┘
                │ EventBus (crossbeam)         │ Core::dispatch
┌───────────────┴──────────────────────────────▼───────────────┐
│ crates/edex-core   sampler thread · PTY sessions · settings  │  no Tauri, no async
└───────────────▲──────────────────────────────┬───────────────┘
                │                              │
        crates/edex-proto (serde types, PROTO_VERSION)
```

Rules that keep it honest:

1. `edex-core` must never gain a `tauri`, `winit` or `tokio` dependency. It uses
   plain threads and `crossbeam-channel`; the whole crate is testable with
   `cargo test` and no display.
2. `edex-proto` is the only contract. Field names are `snake_case` (Rust default)
   and the UI mirrors them in `ui/src/protocol.ts` until `tauri-specta` generates
   bindings.
3. The shell owns no logic. If a handler grows an `if`, it belongs in the core.

## 3. Data flow

**Sampler → UI.** `Sampler::spawn` refreshes `sysinfo` every tick (default 1 s,
clamped 250 ms–10 s), builds a `Snapshot`, caches it for late joiners, and sends
`CoreEvent::Snapshot` on the bus. The shell forwards it; the UI diffs nothing and
simply repaints at 1 Hz (cheap: a few dozen text nodes).

**Terminal.** `CoreCommand::PtyOpen` → `PtyManager::open` spawns the shell through
`portable-pty` (ConPTY on Windows), then starts a reader thread and a reaper
thread. Output is base64-encoded into `PtyData` so escape sequences survive JSON
byte-for-byte; input comes back the same way.

**Why base64 and not a string.** A UTF-8 multibyte character can be split across
two `read()` calls; JSON strings would either corrupt it or force the reader to
buffer until a codepoint boundary. Base64 costs 33 % bandwidth — irrelevant at
terminal volumes — and keeps the core a pure byte pump.

## 4. Old module → new module

| Original (2.2.8) | Lines | New home | State |
|---|---|---|---|
| `_boot.js` | 341 | `apps/desktop/src/main.rs` | skeleton done |
| `_multithread.js` (cluster worker) | 74 | `crates/edex-core/src/sampler.rs` | done |
| `terminal.class.js` + `node-pty` + `ws` | 445 | `crates/edex-core/src/pty.rs`, xterm in UI | slice done |
| `sysinfo.class.js`, `cpuinfo`, `ramwatcher`, `hardwareInspector`, `conninfo`, `clock` | 515 | `sampler.rs` + UI panels | data done, UI partial |
| `netstat.class.js` (+ geoip download) | 168 | future `net.rs` + `maxminddb` crate | not started |
| `filesystem.class.js` (+ `file-icons-match.js`) | 665 | future `fs.rs` + icon index | not started |
| `keyboard.class.js` | 1 238 | UI module + `kb_layouts/*.json` | not started |
| `audiofx.class.js` + 13 wavs | 69 | `howler` in the webview (reuse files) | not started |
| `locationGlobe.class.js` + `encom-globe.js` + `grid.json` | 216 | three.js in the webview | not started |
| `docReader.class.js` (`pdfjs-dist`) | 86 | keep pdf.js in the webview | not started |
| `mediaPlayer.class.js` | 162 | `<video>` in the webview | not started |
| `fuzzyFinder`, `toplist`, `modal`, `updateChecker` | 564 | UI modules | not started |

`settings.json` from the old app parses as-is: `Settings` uses
`#[serde(default)]` so unknown/missing keys never fail a boot.

## 5. Windows findings that cost real time

1. **ConPTY blocks until the terminal answers `ESC[6n`.** `portable-pty` hands you
   the pipe, but the child process does not run until someone replies with a
   cursor-position report. A real emulator (xterm.js) replies on its own; a
   headless consumer must do it, or every session looks dead while producing
   exactly three bytes of output. `PtySpec::auto_reply_dsr` controls this:
   `false` for the webview (otherwise the shell receives a stray `ESC[1;1R` as
   typed input), `true` via `PtySpec::headless()` for the daemon and tests.
2. **`sysinfo` has no load average on Windows** and reports `0,0,0`; the core
   sends `load_avg: null` there so the UI can say "n/a" instead of "0.00".
3. **Disk enumeration is expensive** (~tens of ms). It refreshes every 10th tick,
   not every tick.
4. **A GUI process inherits a thin environment.** `shellenv::login_shell_env`
   reproduces the npm `shell-env` trick: `cmd /C set` on Windows, `$SHELL -ilc env`
   elsewhere, with a pure parser that is unit-tested.
5. **`%TEMP%` may be unwritable for child processes** in this sandbox. Tests use
   `paths::scratch_dir`, which lives under `target/scratch`, not `%TEMP%`.

## 6. Toolchain notes (read before blaming the code)

The Rust installed on this machine reports 1.100.0 and miscompiles at least one
modern crate. What the tree does about it, and what future maintainers should
undo:

* **`infer` 0.22.0 ICEs** — `error: internal compiler error: could not resolve
  trait item being implemented` on `impl Display for Type`. Reproduced in a
  standalone probe crate, so it is the compiler, not our build. It is vendored at
  `vendor/infer` with that one impl rewritten to `write!`, wired through
  `[patch.crates-io]`. Delete the patch and the directory once a stock stable
  toolchain builds the tree.
* **`sysinfo` is pinned to 0.38** in `crates/edex-core/Cargo.toml`. 0.40 was
  rejected while its Windows dependency line failed to build here; 0.38.4 is what
  the code targets, and its API differs slightly (`System::new_all()` is
  infallible, `uptime()`/`load_average()` are not `Result`).
* **Do not pin single tauri crates.** An attempt to hold `tauri` at 2.9 while
  `tauri-runtime-wry` resolved to 2.12 produced eleven trait-mismatch errors
  (`E0053`/`E0046`) that look like code bugs but are version skew. Tauri's
  internal crates must resolve as one wave: keep `tauri = "2"` and let the
  lockfile pin the family.
* **`cargo check` after a partial build can lie.** Mixing check-only artifacts
  with a build produced `crate cfb required to be available in rlib format` and
  `found invalid metadata files for crate serde`. `cargo build` (or a
  `cargo clean` between modes) is the reliable command; the shell links in
  ~1.5 min incrementally.

Verified here: `cargo build -p edex-desktop` → `target/debug/edex-desktop.exe`
(16.3 MB), `cargo test --workspace` → 29 passed.


## 7. Porting plan

- **P0 — skeleton (done).** Workspace, core with tests, shell skeleton, UI slice
  that renders themes + live data + xterm, assets copied.
- **P1 — visual parity.** Port the 20 CSS modules and the DOM structure from
  `ui.html` + `_renderer.js`; theme switcher (`Ctrl+Shift+T` in the old app);
  settings persistence; kiosk/fullscreen toggles; boot intro with the real
  `boot_log.txt`.
- **P2 — system panels.** `netstat` (interface list, per-connection view,
  GeoIP via `maxminddb`), disks, hardware inspector, connection info.
- **P3 — filesystem.** Async directory listing, file-icon index built at build
  time instead of parsing 3.2 MB JSON at startup, media player, pdf reader,
  fuzzy finder.
- **P4 — signature features.** Keyboard visualizer using the 19 `kb_layouts`
  (focused-window key events only — the original never installed a global
  hook), audio cues, three.js globe with the existing point cloud.
- **P5 — ship.** NSIS + MSI bundles, CI matrix, update check, memory/perf pass.

Acceptance targets for P5: idle RSS under 150 MB with terminal + globe, installer
under 15 MB, cold start under 400 ms, 1 Hz sampling without visible jank.

## 8. Risks

| Risk | Mitigation |
|---|---|
| WebView2-only on Windows is fine; Linux WebKitGTK differs (backdrop-filter, WebGL, video codecs) | Windows first; keep a canvas fallback for xterm and CSS without `backdrop-filter` |
| `portable-pty` is a small, low-maintenance crate | the surface used is tiny (open/read/write/resize/kill); a `windows` crate ConPTY backend is a contained fallback |
| Theme JSON stays the old schema forever | it is a data format, not code; adding fields is additive, `PROTO_VERSION` does not move |
| GPL-3.0 inheritance | the rewrite links the original assets and CSS; it stays GPL-3.0-or-later |
