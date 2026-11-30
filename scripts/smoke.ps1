# Release-artifact smoke test.
#
#   pwsh -File scripts/smoke.ps1 [-Seconds 12]
#
# Unit tests cannot catch the failures that actually shipped: a release binary
# that still pointed at the dev server, a WebView2 data directory that was not
# writable, or console children flashing a window. This launches the real exe and
# checks the things a user would notice.

param([int]$Seconds = 12)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\release\edex-desktop.exe'
if (-not (Test-Path $exe)) { throw "build first: cargo build --release -p edex-desktop" }

$log = Join-Path (Split-Path $exe) 'edex-desktop.log'
Remove-Item $log -Force -ErrorAction SilentlyContinue

Get-Process edex-desktop -ErrorAction SilentlyContinue | Stop-Process -Force

# Launch detached: a plain `cmd /c start` leaves the child holding the caller's
# stdio handles, which makes CI/shell wrappers wait for the app to exit.
$app = Start-Process -FilePath $exe -PassThru `
    -RedirectStandardOutput "$env:TEMP\edex-smoke.out" `
    -RedirectStandardError "$env:TEMP\edex-smoke.err"

# 1) the window exists
$window = $null
for ($i = 0; $i -lt 40; $i++) {
    Start-Sleep -Milliseconds 500
    $window = Get-Process -Id $app.Id -ErrorAction SilentlyContinue |
              Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    if ($window) { break }
}
if (-not $window) { throw 'no window appeared within 20 s' }
Start-Sleep -Milliseconds 600`r`n$window.Refresh()`r`nWrite-Output "window: '$($window.MainWindowTitle)'"

# 2) the embedded UI loaded (setup completed), not the dev server
Start-Sleep -Seconds 2
$lines = Get-Content $log -ErrorAction SilentlyContinue
if (-not ($lines -match 'setup: done')) { throw "setup did not finish; log: $($lines -join ' | ')" }
if ($lines -match 'ERR_CONNECTION_REFUSED|localhost:5173') {
    throw 'release build is loading the dev server (custom-protocol missing?)'
}
Write-Output 'log: setup done, no dev-server fallback'

# 3) no console windows flashing from child processes.
#    Sampling the process list by name is enough: the app spawns netstat every
#    few seconds, and WMI parent queries are far too slow for a polling loop.
$flashed = 0
$deadline = (Get-Date).AddSeconds($Seconds)
while ((Get-Date) -lt $deadline) {
    foreach ($child in Get-Process netstat, route, reg, conhost -ErrorAction SilentlyContinue) {
        if ($child.ProcessName -eq 'conhost') { continue }  # owns our own console
        if ($child.MainWindowHandle -ne 0) { $flashed++ }
    }
    Start-Sleep -Milliseconds 200
}
if ($flashed -gt 0) { throw "$flashed visible console windows from child processes" }
Write-Output "no console windows in $Seconds s"


# Clean up: leaving the app running keeps the caller's process tree (and its
# captured output) alive, which makes this script look hung in CI.
Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 400
Write-Output 'SMOKE OK'
