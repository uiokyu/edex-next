import '@xterm/xterm/css/xterm.css';
import './edex.css';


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
import { renderConnections, renderSnapshot, setLatency, setLocation, setNetworkInfo } from './panels';
import type { CoreEvent, FsEntry, Settings } from './protocol';
import { TerminalTabs } from './terminals';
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
let tabs: TerminalTabs;
let filePanel: FilePanel;
let globe: Globe | null = null;
let themeGlobe: { base: string; marker: string } | null = null;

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

const TAB_LABELS = ['MAIN SHELL', 'SHELL 2', 'SHELL 3', 'SHELL 4', 'SHELL 5'];

function startTerminals(theme: TerminalTheme): TerminalTabs {
  const instance = new TerminalTabs(el('term-tabs'), el('term'), theme, SESSION);
  instance.mount(TAB_LABELS);

  instance.onData((id, data) => {
    if (hasBackend) {
      void api.dispatch({ cmd: 'pty_input', session: id, data: b64encode(data) }).catch(() => {});
      return;
    }
    // Demo mode: echo locally so the tab bar is still explorable.
    instance.write(id, encoder.encode(data === '\r' ? '\r\n' : data));
  });

  instance.onResize((id, cols, rows) => {
    if (hasBackend) {
      void api.dispatch({ cmd: 'pty_resize', session: id, cols, rows }).catch(() => {});
    }
  });

  instance.onStart((id, cols, rows) => void openSession(id, cols, rows));

  if (!hasBackend) {
    el('term-hint').textContent = 'demo mode (no PTY)';
    const first = instance.activeTab;
    if (first) {
      for (const line of demoTypedLines) first.terminal.writeln(line);
      first.terminal.write('\x1b[1;36mdemo>\x1b[0m ');
    }
  } else {
    el('term-hint').textContent = 'local shell';
  }

  return instance;
}

/// Opens a PTY *after* the event subscription exists: ConPTY emits its startup
/// cursor query immediately, and a subscriber that arrives one frame later
/// misses it and deadlocks the shell.
async function openSession(id: string, cols: number, rows: number): Promise<void> {
  if (!hasBackend) return;
  try {
    await api.dispatch({
      cmd: 'pty_open',
      session: id,
      shell: null,
      cwd: null,
      cols,
      rows,
    });
  } catch (error) {
    tabs.write(id, encoder.encode(`\r\n\x1b[31mfailed to start shell: ${String(error)}\x1b[0m\r\n`));
    return;
  }

  // Safety net: if the shell's banner was printed before this webview finished
  // subscribing, the live stream starts mid-screen. Ask the core for its tail.
  for (const delay of [400, 1200]) {
    await sleep(delay);
    if (tabs.hasOutput(id)) return;
    const replay = await api.ptyReplay(id);
    if (replay) tabs.write(id, b64decode(replay));
  }
}

function handleCoreEvent(event: CoreEvent): void {
  switch (event.type) {
    case 'pty_data':
      tabs.write(event.session, b64decode(event.data));
      break;
    case 'pty_exit':
      tabs.write(
        event.session,
        encoder.encode(
          `\r\n\x1b[2m[shell exited${event.code === null ? '' : ` with code ${event.code}`}]\x1b[0m\r\n`,
        ),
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

  if (tabs) {
    tabs.applyTheme(terminalTheme);
  }
  themeGlobe = terminalTheme.globe;
  globe?.setPalette(terminalTheme.globe.base, terminalTheme.globe.marker);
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
        void api.dispatch({ cmd: 'pty_input', session: tabs.activeId, data: b64encode(cmd) }).catch(
          () => {},
        );
      } else {
        tabs.writeActive(cmd);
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
  tabs.setFontSize(applied.termFontSize);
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

async function pollNetInfo(): Promise<void> {
  const info = await api.netInfo();
  if (info) setNetworkInfo(info);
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
  // Capture phase: xterm consumes keydown inside its textarea, so a bubbling
  // listener never sees Ctrl+1..5 / Ctrl+Shift+S while the terminal has focus.
  window.addEventListener('keydown', (event) => {
    const ctrl = event.ctrlKey || event.metaKey;

    if (ctrl && event.key.toLowerCase() === 'p') {
      event.preventDefault();
      event.stopPropagation();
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

    if (ctrl && !event.shiftKey && /^[1-5]$/.test(event.key)) {
      event.preventDefault();
      tabs.activate(Number(event.key) - 1);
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
      tabs.clearActive();
      return;
    }

    if (ctrl && event.key.toLowerCase() === 'l') {
      event.preventDefault();
      void filePanel.load();
    }
  }, { capture: true });
}

async function main(): Promise<void> {
  settings = await api.settings();
  // An explicit ?theme= wins so a theme (and its layout) can be previewed or
  // screenshotted without touching the stored settings.
  themeId =
    new URLSearchParams(location.search).get('theme') ?? settings?.theme ?? 'tron';

  let terminalTheme: TerminalTheme;
  try {
    terminalTheme = await applyTheme(await loadTheme(themeId));
  } catch (error) {
    console.error(`theme "${themeId}" failed, falling back to tron`, error);
    themeId = 'tron';
    terminalTheme = await applyTheme(await loadTheme('tron'));
  }
  themeGlobe = terminalTheme.globe;
  audio.setEnabled(settings?.audio ?? true);

  startClock();
  const booting = showBoot(settings?.bootIntro ?? true);

  tabs = startTerminals(terminalTheme);
  filePanel = new FilePanel(el('fs'), {
    open: openEntry,
    system: (entry) => void api.openPath(entry.path).catch(() => {}),
  });
  await filePanel.load(settings?.cwd);

  await booting;
  await wireEvents();
  // First tab starts only now: its PTY output has a subscriber.
  tabs.activate(0);
  await initKeyboard(settings?.keyboard ?? 'en-US');

  // The globe payload is ~1 MB; never let it hold up the socket table, the
  // shortcuts or anything else that is already ready to run.
  void pollConnections();
  void pollLatency();
  void pollNetInfo();
  window.setInterval(() => void pollConnections(), 4_000);
  window.setInterval(() => void pollLatency(), 5_000);
  window.setInterval(() => void pollNetInfo(), 60_000);
  window.addEventListener('resize', () => globe?.resize());
  bindShortcuts();
  void initGlobe().then(() => {
    if (globe && themeGlobe) globe.setPalette(themeGlobe.base, themeGlobe.marker);
  });
  void pollLocation();
  window.setInterval(() => void pollLocation(), 30 * 60_000);

  el('fs-shortcut').textContent = 'ctrl+p find';
  tabs.activeTab?.terminal.focus();

  window.addEventListener('beforeunload', () => {
    if (hasBackend) {
      for (const id of tabs.sessions()) {
        void api.dispatch({ cmd: 'pty_close', session: id }).catch(() => {});
      }
    }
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

