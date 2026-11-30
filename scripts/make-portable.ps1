# Builds the portable Windows package: one folder, one exe, zip it up.
#
#   pwsh -File scripts/make-portable.ps1
#
# The exe already embeds the UI; the package only needs a sample settings file
# (portable mode writes settings.json next to the binary) and the licence.

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$version = (Get-Content (Join-Path $root 'Cargo.toml') | Select-String '^version' | Select-Object -First 1).ToString() -replace '.*"(.+)".*', '$1'
$exe = Join-Path $root 'target\release\edex-desktop.exe'

if (-not (Test-Path $exe)) {
    throw "Build the app first: cargo build --release -p edex-desktop"
}

$name = "edex-$version-windows-x64"
$out = Join-Path $root "dist\$name"
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Path $out -Force | Out-Null

Copy-Item $exe (Join-Path $out 'eDEX.exe')
Copy-Item (Join-Path $root 'LICENSE') $out
Copy-Item (Join-Path $root 'docs\ui-desktop.png') $out

$settings = @'
{
  "theme": "tron",
  "shell": "powershell.exe",
  "keyboard": "en-US",
  "cwd": "",
  "termFontSize": 15,
  "audio": true,
  "forceFullscreen": true,
  "kiosk": false,
  "sampleIntervalMs": 1000,
  "topProcesses": 12,
  "bootIntro": true
}
'@
Set-Content -Path (Join-Path $out 'settings.json') -Value $settings -Encoding UTF8

$readme = @"
eDEX $version — portable Windows build

Double-click eDEX.exe. It runs borderless and fullscreen; Alt+F4 quits.

Requirements
  Windows 10 1803+ / Windows 11 with the WebView2 runtime (preinstalled on
  current systems; otherwise install the Evergreen runtime from Microsoft).

Files
  eDEX.exe        the application (UI embedded)
  settings.json   theme, shell, keyboard, sampling; edit and restart
  LICENSE         GPL-3.0

Portable mode
  Settings are stored next to this file. The WebView2 profile is created in
  .\webview2\ on first run, so the folder can live on a USB stick.

Shortcuts
  Ctrl+1..5            switch terminal tab
  Ctrl+P               fuzzy find files
  Ctrl+Shift+S         settings
  Ctrl+Shift+T         theme picker
  Ctrl+Shift+K         clear terminal
  Ctrl+L               back to home directory in the file panel
  Esc                  close an overlay
"@
Set-Content -Path (Join-Path $out 'README.txt') -Value $readme -Encoding UTF8

$zip = Join-Path $root "dist\$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $out '*') -DestinationPath $zip -CompressionLevel Optimal

$size = [math]::Round((Get-Item $zip).Length / 1MB, 1)
Write-Output "portable package: $zip ($size MB)"
