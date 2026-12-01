# eDEX 0.1.0

First public build of the Rust core rewrite of
[eDEX-UI](https://github.com/GitSquared/edex-ui).

A borderless, fullscreen desktop app: five real terminals, live system panels, a
file manager with PDF/media previews, the socket table, connectivity probes, the
globe, 21 themes (including their layout variants), 19 keyboard layouts, and a
settings page that actually validates what you type.

## Assets

| File | Size | SHA-256 |
|---|---|---|
| `eDEX_0.1.0_x64-setup.exe` | 5.61 MB | `2d4bd31cafac401880ba38a599a2d5437aca963319b82300707b94eea7ca29c5` |
| `edex-0.1.0-windows-x64.zip` | 6.71 MB | `62039a6e79e1f6d61731bb4aa50cfa54ba1c7d1467398d7da12eda183904187d` |

Verify on Windows:

```powershell
Get-FileHash .\eDEX_0.1.0_x64-setup.exe -Algorithm SHA256
```

## Requirements

- Windows 10 1803+ or Windows 11 (x64)
- WebView2 runtime (preinstalled on current Windows; the installer links to it)
- No admin rights, no Node, no Python

## Install

- **Installer**: run `eDEX_0.1.0_x64-setup.exe`. It installs per user and adds a
  Start-menu entry.
- **Portable**: unzip `edex-0.1.0-windows-x64.zip`, run `eDEX.exe`. It writes
  `settings.json` and a `webview2\` profile next to the executable, so the folder
  can live on a USB stick.

`Alt+F4` quits.

## What is in this build

- Rust core (`edex-core`): sampler, ConPTY terminals, filesystem, socket table,
  connectivity and location probes, settings — no windowing dependency.
- Tauri 2 desktop shell (single 14 MB exe, UI embedded) plus `edex-serve` for
  browser/headless use.
- Five terminal tabs, each with its own PTY session and a replayable output tail.
- Themes carry their original `injectCSS` layout variants (`-notype` hides the
  keyboard, `disrupted` shifts the shell, `typeleft` swaps panels).
- Settings page with clamping and validation, persisted to
  `%APPDATA%\edex\settings.json` or next to the binary in portable mode.

## Known limitations

- Per-connection GeoIP is not implemented; only the public IP is located.
- No window transparency/acrylic, no auto-updater.
- Windows x64 only in this release.

## Notes

GPL-3.0-or-later, because it is a derivative of eDEX-UI by Gabriel Saillard.
Art assets keep their original authors' copyright. Not affiliated with the
original author.
