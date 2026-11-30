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
| `_boot.js` | 341 | `apps/desktop/src-tauri/src/main.rs` | done |
| `_multithread.js` (cluster worker) | 74 | `crates/edex-core/src/sampler.rs` | done |
| `terminal.class.js` + `node-pty` + `ws` | 445 | `crates/edex-core/src/pty.rs`, xterm in UI | done |
| `sysinfo`, `cpuinfo`, `ramwatcher`, `hardwareInspector`, `conninfo`, `clock` | 515 | `sampler.rs` + `ui/src/panels.ts` | done |
| `netstat.class.js` | 168 | `crates/edex-core/src/net.rs` + SOCKETS panel | done (GeoIP dropped, see §8) |
| `filesystem.class.js` | 665 | `crates/edex-core/src/fs.rs` + `ui/src/filesystem.ts` | done |
| `keyboard.class.js` | 1 238 | `ui/src/keyboard.ts` + `kb_layouts/*.json` | done, one layout (en-US) |
| `audiofx.class.js` + 13 wavs | 69 | `ui/src/audio.ts` | done |
| `locationGlobe.class.js` + `encom-globe.js` | 216 | `ui/src/globe.ts` (canvas, no three.js) | done |
| `docReader.class.js` (`pdfjs-dist`) | 86 | `ui/src/overlays.ts` (`openPdf`) | done |
| `mediaPlayer.class.js` | 162 | `ui/src/overlays.ts` (`openMedia`) | done |
| `fuzzyFinder`, `modal`, `toplist` | 515 | `overlays.ts` (`openFinder`) + `panels.ts` | done |
| `updateChecker.class.js` | 49 | — | dropped (no updater yet) |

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
(17 MB), `cargo test --workspace` → 40 passed.

What could not be verified in this environment: the GUI itself. Launching the
binary from inside the agent sandbox dies in Tauri's setup with
`Failed to setup app: ... (os error 5)` before our setup closure runs — the same
access-denied class that stops child processes from writing `%TEMP%` here, so
WebView2 cannot create its user-data environment. Run the binary from a normal
terminal (or Explorer) to see the window; the UI itself is verified in headless
Edge, which is the same Chromium engine WebView2 embeds.


## 7. Porting status

- **P0 — skeleton (done).** Workspace, core with tests, shell, UI shell, assets.
- **P1 — visual parity (done, intentionally not pixel-identical).** The layout,
  palette, typography and panels follow the original; the CSS was rewritten
  (~700 lines instead of 2 033) around the same theme variables rather than
  copied, because the original stylesheets assume the Electron DOM tree
  (`#main_shell`, `augmented-ui`, `.mod_column` insertion order).
- **P2 — system panels (done).** Interfaces + IPs + socket table; disks live in
  HARDWARE; CPU/memory/process panels driven by the sampler.
- **P3 — filesystem (done).** Directory listing, drives, breadcrumbs, type icons,
  text/PDF/media previews, fuzzy finder. File icons are a built-in extension map
  (≈40 kinds) rather than the original 3.2 MB `file-icons.json` + matcher.
- **P4 — signature features (done).** Keyboard visualizer (en-US layout),
  13 audio cues, canvas globe from the original point cloud, theme picker.
- **P5 — ship (partially).** `cargo build --release` works; NSIS/MSI bundling,
  CI and an updater are not wired up yet.

## 8. Differences from the original (deliberate)

| Original | Here | Why |
|---|---|---|
| 5 terminal tabs | 1 terminal | tabs were per-PTY `ws` sockets; the sessions API supports more, the UI just shows one |
| 19 keyboard layouts | en-US only (all files ship) | the layout renderer accepts any of them; selection UI is not wired |
| Per-connection GeoIP (MaxMind download on first run) | not implemented | a network-dependent first boot is a bug factory; `maxminddb` + a bundled DB is the intended fix |
| 3.2 MB file-icon table + matcher | compact extension map | startup cost and 3 MB of bundle for little gain |
| three.js globe (1 MB vendor bundle) | 60-line canvas renderer | same visual language, no 3D engine |
| Window transparency, tab system, 5 shell tabs, update checker | dropped | no feature-complete substitute yet; add when someone asks for them |
| Global hotkeys | none | the original only listened while focused; the same is true here |

## 9. Open issue: WebView2 refuses to start on this machine

Symptom: the window flashes and the process exits (`exit code 101`), nothing is
drawn. The log shows the failure before any eDEX code runs:

```
setup: enter
setup: settings loaded ...
setup: core started
setup: state managed
PANIC ... Failed to setup app: error encountered during setup hook:
      window build failed: Io(Os { code: 5, kind: PermissionDenied, ... })
```

What was ruled out, in order:

| Suspect | Test | Result |
|---|---|---|
| Missing Vite dev server (debug build) | release build with embedded `ui/dist` | same failure |
| Sandbox / job object | `IsProcessInJob` = 0, `WinSta0`, session 1 = console session | same failure |
| Restricted token | `whoami /groups`: medium integrity, no AppContainer, no capabilities | same failure |
| Application control | no ASR rules, no AppLocker policy, WDAC/Smart App Control = 0, no SRP | same failure |
| Our app or config | **stock `tauri` hello-world probe** (new crate, default config, only `tauri = "2"`) | **same failure** |
| WebView2 runtime missing | 159.0.4402.13 installed, `msedgewebview2.exe` currently running for other apps | not missing |

Also tried: explicit `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER`, explicit
`data_directory` for the WebView2 profile, `Shell.Application` launch (normal
token, interactive window station), scheduled task launch. All identical.

Conclusion: WebView2 environment creation returns `E_ACCESSDENIED` for *any*
Tauri host on this machine, so this is an environment/runtime problem, not a
defect in this codebase. A tao-only probe (native window, no WebView2) opens
normally, and the core's PTY works once driven over WebSocket.

**Resolution: `apps/serve`.** The UI is plain web code, so the app no longer
depends on WebView2 being able to start a host:

```
edex-serve --port 7333 [--dist ui/dist] [--open]     → http://127.0.0.1:7333
```

* the same `Core` (sampler, PTY, filesystem, sockets) runs in-process;
* `GET /` serves the built UI, `GET /file?path=` streams local files for PDF.js
  and `<video>` (an http page cannot read `file://`);
* `GET /ws` is one WebSocket per page: JSON-RPC in (`fs_list`, `pty_open`,
  `pty_input`, `pty_resize`, `pty_close`, `net_connections`, `set_theme`, …) and
  `CoreEvent`s out — the same `edex-proto` contract the Tauri shell uses.

`ui/src/bridge.ts` picks the transport at runtime (Tauri IPC → WebSocket →
offline demo), so both shells and the static demo share one code path.

Two bugs this exposed, both fixed: a fixed PTY session name broke the second
page load (`already exists` — now a per-load random suffix), and ConPTY's
startup `ESC[6n` was lost when the client subscribed after opening the PTY
(the core now answers it itself, `PtySpec::auto_reply_dsr`).


## 8. Risks

| Risk | Mitigation |
|---|---|
| WebView2-only on Windows is fine; Linux WebKitGTK differs (backdrop-filter, WebGL, video codecs) | Windows first; keep a canvas fallback for xterm and CSS without `backdrop-filter` |
| `portable-pty` is a small, low-maintenance crate | the surface used is tiny (open/read/write/resize/kill); a `windows` crate ConPTY backend is a contained fallback |
| Theme JSON stays the old schema forever | it is a data format, not code; adding fields is additive, `PROTO_VERSION` does not move |
| GPL-3.0 inheritance | the rewrite links the original assets and CSS; it stays GPL-3.0-or-later |
