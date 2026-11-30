import '@xterm/xterm/css/xterm.css';
import './edex.css';

import { FitAddon } from '@xterm/addon-fit';
import { Terminal } from '@xterm/xterm';

import { api } from './api';
import { audio } from './audio';
import { hasBackend, onCoreEvent } from './bridge';
import { demoBootLines, demoTypedLines } from './demo';
import { FilePanel } from './filesystem';
import { el } from './format';
import { Globe } from './globe';
import { KeyboardView, type KeyboardLayout } from './keyboard';
import {
  closeOverlay,
  openFinder,
  openMedia,
  openPdf,
  openSettings,
  openText,
  openThemes,
  overlayOpen,
} from './overlays';
import { renderConnections, renderSnapshot, setLatency, setLocation } from './panels';
import type { CoreEvent, FsEntry, Settings } from './protocol';
import { applyTheme, loadTheme, type TerminalTheme } from './theme';

// Unique per page load: the core keeps PTY sessions alive across reloads, and a
// fixed name would make the second load fail with "already exists".
const SESSION = `main-${Math.random().toString(36).slice(2, 10)}`;
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const AUDIO_EXT = new Set(['mp3', 'wav', 'flac', 'ogg', 'm4a']);
const VIDEO_EXT = new Set(['mp4', 'mkv', 'webm', 'mov', 'avi']);
const TEXT_EXT = new Set([
  'txt', 'md', 'log', 'json', 'toml', 'yaml', 'yml', 'xml', 'csv', 'ini', 'env',
  'ts', 'tsx', 'js', 'jsx', 'rs', 'py', 'go', 'c', 'h', 'cpp', 'hpp', 'cs',
  'java', 'kt', 'rb', 'php', 'sh', 'ps1', 'bat', 'cmd', 'css', 'scss', 'html',
]);

let settings: Settings | undefined;
let themeId = 'tron';
let term: Terminal;
let filePanel: FilePanel;
let globe: Globe | null = null;

// ---------------------------------------------------------------- base64 glue

const encoder = new TextEncoder();

function b64encode(input: string): string {
  const bytes = encoder.encode(input);
  let binary = '';
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary);
}

function b64decode(input: string): Uint8Array {
  const binary = atob(input);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

// ------------------------------------------------------------------ terminal

function startTerminal(theme: TerminalTheme): Terminal {
  const terminal = new Terminal({
    fontFamily: theme.fontFamily,
    fontSize: theme.fontSize,
    cursorStyle: theme.cursorStyle,
    cursorBlink: true,
    theme: theme.theme,
    scrollback: 5_000,
    allowTransparency: false,
  });

  const fit = new FitAddon();
  terminal.loadAddon(fit);
  terminal.open(el('term'));
  fit.fit();

  const observer = new ResizeObserver(() => {
    try {
      fit.fit();
    } catch {
      // Panel hidden during boot; the next resize settles it.
    }
  });
  observer.observe(el('terminal-panel'));

  if (hasBackend) {
    terminal.onData((data) => {
      void api.dispatch({ cmd: 'pty_input', session: SESSION, data: b64encode(data) }).catch(() => {});
    });
    terminal.onResize(({ cols, rows }) =>
      void api.dispatch({ cmd: 'pty_resize', session: SESSION, cols, rows }).catch(() => {}),
    );
  } else {
    el('term-hint').textContent = 'demo mode (no PTY)';
    for (const line of demoTypedLines) terminal.writeln(line);
    terminal.write('\x1b[1;36mdemo>\x1b[0m ');
    let buffer = '';
    terminal.onData((data) => {
      if (data === '\r') {
        terminal.write('\r\n');
        if (buffer.trim()) terminal.writeln(`  (would send ${buffer.length} chars to the shell)`);
        buffer = '';
        terminal.write('\x1b[1;36mdemo>\x1b[0m ');
      } else if (data === '\u007f') {
        if (buffer.length > 0) {
          buffer = buffer.slice(0, -1);
          terminal.write('\b \b');
        }
      } else if (data >= ' ') {
        buffer += data;
        terminal.write(data);
      }
    });
  }

  return terminal;
}

/// Opens the PTY *after* the event subscription exists: ConPTY emits its
/// startup cursor query immediately, and a subscriber that arrives one frame
/// later misses it and deadlocks the shell.
async function openTerminalSession(): Promise<void> {
  if (!hasBackend) return;
  el('term-hint').textContent = 'local shell';
  try {
    await api.dispatch({
      cmd: 'pty_open',
      session: SESSION,
      shell: null,
      cwd: null,
      cols: term.cols,
      rows: term.rows,
    });
  } catch (error) {
    term.writeln(`\x1b[31mfailed to start shell: ${String(error)}\x1b[0m`);
  }
}

function handleCoreEvent(event: CoreEvent): void {
  switch (event.type) {
    case 'pty_data':
      term.write(b64decode(event.data));
      break;
    case 'pty_exit':
      term.write(
        `\r\n\x1b[2m[shell exited${event.code === null ? '' : ` with code ${event.code}`}]\x1b[0m\r\n`,
      );
      audio.play('error');
      break;
    case 'snapshot':
      renderSnapshot(event);
      break;
    case 'notice':
      console.info(`[core:${event.level}] ${event.message}`);
      break;
  }
}

// --------------------------------------------------------------------- files

function openEntry(entry: FsEntry): void {
  audio.play('folder');
  if (entry.ext === 'pdf') {
    void openPdf(entry.path);
  } else if (AUDIO_EXT.has(entry.ext) || VIDEO_EXT.has(entry.ext)) {
    openMedia(entry.path, entry.ext);
  } else if (TEXT_EXT.has(entry.ext)) {
    void openText(entry.path);
  } else {
    void api.openPath(entry.path).catch((error) => console.warn('open failed', error));
  }
}

// -------------------------------------------------------------------- chrome

function startClock(): void {
  const clock = el('clock');
  const paint = () => {
    clock.textContent = new Date().toLocaleTimeString('en-GB', { hour12: false });
  };
  paint();
  window.setInterval(paint, 1_000);
}

async function showBoot(enabled: boolean): Promise<void> {
  const boot = el('boot');
  el('shell').hidden = false;
  if (!enabled) {
    boot.remove();
    return;
  }

  const log = el('boot-log') as HTMLPreElement;
  for (const line of demoBootLines) {
    log.textContent += `${line}\n`;
    await sleep(55 + Math.random() * 45);
  }
  await sleep(220);
  boot.classList.add('done');
  await sleep(520);
  boot.remove();
}

async function applyThemeById(id: string): Promise<void> {
  const theme = await loadTheme(id);
  const terminalTheme = await applyTheme(theme);
  themeId = id;

  if (term) {
    term.options.theme = terminalTheme.theme;
    term.options.fontFamily = terminalTheme.fontFamily;
    term.options.fontSize = terminalTheme.fontSize;
    term.options.cursorStyle = terminalTheme.cursorStyle;
  }
  filePanel?.refresh();
  globe?.resize();
}

// ------------------------------------------------------------------- modules

let keyboardView: KeyboardView | null = null;

async function initKeyboard(layout: string): Promise<void> {
  if (!keyboardView) {
    keyboardView = new KeyboardView(el('keyboard'));
    keyboardView.setHandler((cmd) => {
      if (hasBackend) {
        void api.dispatch({ cmd: 'pty_input', session: SESSION, data: b64encode(cmd) }).catch(() => {});
      } else {
        term.write(cmd);
      }
    });
    // Registered once, not per layout change: re-init must not stack listeners.
    window.addEventListener('keydown', (event) => {
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      keyboardView?.highlight(event);
      audio.play('keyboard');
    });
  }

  try {
    const response = await fetch(`assets/kb_layouts/${layout}.json`);
    keyboardView.render((await response.json()) as KeyboardLayout);
  } catch (error) {
    console.warn(`keyboard layout "${layout}" unavailable`, error);
  }
}

const DEFAULT_SETTINGS: Settings = {
  theme: 'tron',
  shell: '',
  keyboard: 'en-US',
  cwd: '',
  termFontSize: 15,
  audio: true,
  forceFullscreen: true,
  kiosk: false,
  sampleIntervalMs: 1000,
  topProcesses: 12,
  bootIntro: true,
};

async function loadChoices(): Promise<{ themes: string[]; keyboards: string[] }> {
  const read = async (url: string, fallback: string[]): Promise<string[]> => {
    try {
      const response = await fetch(url);
      if (!response.ok) throw new Error(String(response.status));
      return (await response.json()) as string[];
    } catch {
      return fallback;
    }
  };
  return {
    themes: await read('assets/themes/index.json', [settings?.theme ?? 'tron']),
    keyboards: await read('assets/kb_layouts/index.json', [settings?.keyboard ?? 'en-US']),
  };
}

async function applySettings(next: Settings): Promise<void> {
  let applied = next;
  try {
    applied = await api.setSettings(next);
  } catch (error) {
    console.warn('settings were not accepted, keeping the previous values', error);
    return;
  }
  settings = applied;

  if (applied.theme !== themeId) {
    await applyThemeById(applied.theme);
  }
  term.options.fontSize = applied.termFontSize;
  audio.setEnabled(applied.audio);
  await initKeyboard(applied.keyboard);

  if (inTauriShell()) {
    const windowApi = (globalThis as { __TAURI__?: { window?: { getCurrentWindow?: () => { setFullscreen: (v: boolean) => Promise<void> } } } }).__TAURI__?.window;
    try {
      await windowApi?.getCurrentWindow?.().setFullscreen(applied.forceFullscreen);
    } catch (error) {
      console.warn('fullscreen change rejected', error);
    }
  }

  audio.play('granted');
  el('settings-hint').textContent = 'saved';
  window.setTimeout(() => {
    el('settings-hint').textContent = 'ctrl+shift+s settings';
  }, 1500);
}

function inTauriShell(): boolean {
  return Boolean((globalThis as { __TAURI__?: unknown }).__TAURI__);
}

async function pollLatency(): Promise<void> {
  const reports = await api.probeLatency();
  setLatency(reports);
}

async function pollLocation(): Promise<void> {
  const location = await api.location();
  if (!location) return;
  setLocation(location);
  globe?.setMarker(location.lat, location.lon);
}

async function initGlobe(): Promise<void> {
  const canvas = el<HTMLCanvasElement>('globe');
  const instance = new Globe(canvas);
  try {
    await instance.load();
    instance.start();
    globe = instance;
    new ResizeObserver(() => instance.resize()).observe(canvas);
  } catch (error) {
    console.warn('globe data unavailable', error);
  }
}

async function pollConnections(): Promise<void> {
  const rows = await api.connections();
  renderConnections(rows);
}

// ---------------------------------------------------------------------- main

async function wireEvents(): Promise<void> {
  const snapshot = await api.snapshot();
  if (snapshot) renderSnapshot(snapshot);

  if (hasBackend) {
    await onCoreEvent(handleCoreEvent);
    el('core-tag').textContent = 'CORE ONLINE';
    el('core-tag').classList.add('live');
  } else {
    el('core-tag').textContent = 'BROWSER DEMO';
    window.setInterval(() => void api.snapshot().then((s) => s && renderSnapshot(s)), 1_000);
  }
}

function bindShortcuts(): void {
  window.addEventListener('keydown', (event) => {
    const ctrl = event.ctrlKey || event.metaKey;

    if (ctrl && event.key.toLowerCase() === 'p') {
      event.preventDefault();
      const entries = filePanel.current?.entries ?? [];
      openFinder(entries, {
        onFile: openEntry,
        onDir: (entry) => void filePanel.load(entry.path),
      });
      return;
    }

    if (ctrl && event.shiftKey && event.key.toLowerCase() === 't') {
      event.preventDefault();
      void openThemes(themeId, (id) => {
        void applyThemeById(id).then(() => {
          void api.dispatch({ cmd: 'set_theme', id }).catch(() => {});
          void api.saveSettings().catch(() => {});
        });
        audio.play('granted');
      });
      return;
    }

    if (ctrl && event.shiftKey && event.key.toLowerCase() === 's') {
      event.preventDefault();
      void loadChoices().then((choices) => {
        openSettings(settings ?? DEFAULT_SETTINGS, choices, applySettings);
      });
      return;
    }

    if (event.key === 'Escape' && overlayOpen()) {
      event.preventDefault();
      closeOverlay();
      return;
    }

    if (ctrl && event.shiftKey && event.key.toLowerCase() === 'k') {
      event.preventDefault();
      term.clear();
      return;
    }

    if (ctrl && event.key.toLowerCase() === 'l') {
      event.preventDefault();
      void filePanel.load();
    }
  });
}

async function main(): Promise<void> {
  settings = await api.settings();
  themeId = settings?.theme ?? new URLSearchParams(location.search).get('theme') ?? 'tron';

  let terminalTheme: TerminalTheme;
  try {
    terminalTheme = await applyTheme(await loadTheme(themeId));
  } catch (error) {
    console.error(`theme "${themeId}" failed, falling back to tron`, error);
    themeId = 'tron';
    terminalTheme = await applyTheme(await loadTheme('tron'));
  }
  audio.setEnabled(settings?.audio ?? true);

  startClock();
  const booting = showBoot(settings?.bootIntro ?? true);

  term = startTerminal(terminalTheme);
  filePanel = new FilePanel(el('fs'), {
    open: openEntry,
    system: (entry) => void api.openPath(entry.path).catch(() => {}),
  });
  await filePanel.load(settings?.cwd);

  await booting;
  await wireEvents();
  await openTerminalSession();
  await initKeyboard(settings?.keyboard ?? 'en-US');

  // The globe payload is ~1 MB; never let it hold up the socket table, the
  // shortcuts or anything else that is already ready to run.
  void pollConnections();
  void pollLatency();
  window.setInterval(() => void pollConnections(), 4_000);
  window.setInterval(() => void pollLatency(), 5_000);
  window.addEventListener('resize', () => globe?.resize());
  bindShortcuts();
  void initGlobe();
  void pollLocation();
  window.setInterval(() => void pollLocation(), 30 * 60_000);

  el('fs-shortcut').textContent = 'ctrl+p find';
  term.focus();

  window.addEventListener('beforeunload', () => {
    if (hasBackend) void api.dispatch({ cmd: 'pty_close', session: SESSION }).catch(() => {});
  });

  // Dev affordance: `?overlay=themes|finder|settings` opens an overlay on boot
  // so the panels can be screenshotted headlessly without scripting the UI.
  const overlay = new URLSearchParams(location.search).get('overlay');
  if (overlay === 'themes') {
    void openThemes(themeId, (id) => void applyThemeById(id));
  } else if (overlay === 'finder') {
    openFinder(filePanel.current?.entries ?? [], {
      onFile: openEntry,
      onDir: (entry) => void filePanel.load(entry.path),
    });
  } else if (overlay === 'settings') {
    void loadChoices().then((choices) => {
      openSettings(settings ?? DEFAULT_SETTINGS, choices, applySettings);
    });
  }
}

void main().catch((error) => {
  console.error('[ui] fatal', error);
  document.body.textContent = `eDEX failed to start: ${String(error)}`;
});

