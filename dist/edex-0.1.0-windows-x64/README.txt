eDEX 0.1.0 鈥?portable Windows build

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
