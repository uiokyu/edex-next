import '@xterm/xterm/css/xterm.css';
import './edex.css';

import { FitAddon } from '@xterm/addon-fit';
import { Terminal } from '@xterm/xterm';

import { invoke, inTauri, onCoreEvent, send } from './bridge';
import { demoBootLines, demoSnapshot, demoTypedLines } from './mock';
import type { CoreCommand, CoreEvent, Settings, Snapshot } from './protocol';
import { applyTheme, loadTheme, type TerminalTheme } from './theme';

const SESSION = 'main';

function el<T extends HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error(`missing element #${id}`);
  return node as T;
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

// ---------------------------------------------------------------- formatting

function fmtBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB'];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value >= 100 ? 0 : 1)} ${units[unit]}`;
}

function fmtRate(bytesPerSecond: number): string {
  return `${fmtBytes(bytesPerSecond)}/s`;
}

function fmtUptime(seconds: number): string {
  const d = Math.floor(seconds / 86_400);
  const h = Math.floor((seconds % 86_400) / 3_600);
  const m = Math.floor((seconds % 3_600) / 60);
  return d > 0 ? `${d}d ${h}h ${m}m` : `${h}h ${m}m`;
}

const pct = (value: number) => `${Math.min(100, Math.max(0, value)).toFixed(1)}%`;

function meter(value: number, max: number): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'meter';
  const fill = document.createElement('span');
  fill.style.width = `${Math.min(100, Math.max(0, (value / (max || 1)) * 100))}%`;
  wrap.append(fill);
  return wrap;
}

function kv(parent: HTMLElement, key: string, value: string, emphasis = false): void {
  const row = document.createElement('div');
  row.className = 'kv';
  const k = document.createElement('span');
  k.className = 'k';
  k.textContent = key;
  const v = document.createElement('span');
  v.className = emphasis ? 'v strong' : 'v';
  v.textContent = value;
  row.append(k, v);
  parent.append(row);
}

// ------------------------------------------------------------------ rendering

function renderSnapshot(snap: Snapshot): void {
  el('host').textContent = snap.host;
  el('uptime').textContent = `UP ${fmtUptime(snap.uptime_secs)}`;

  const sys = el('sys');
  sys.replaceChildren();
  kv(sys, 'HOST', snap.host);
  kv(sys, 'OS', snap.os);
  kv(sys, 'CORES', String(snap.cpu.cores));
  kv(sys, 'CPU', snap.cpu.brand || 'unknown');
  kv(sys, 'CLOCK', `${snap.cpu.freq_mhz} MHz`);

  const cpu = el('cpu');
  cpu.replaceChildren();
  const readout = document.createElement('div');
  readout.className = 'readout';
  readout.textContent = pct(snap.cpu.usage);
  const sub = document.createElement('div');
  sub.className = 'readout-sub';
  sub.textContent = snap.cpu.load_avg
    ? `load ${snap.cpu.load_avg.map((n) => n.toFixed(2)).join(' ')}`
    : 'load n/a';
  const cores = document.createElement('div');
  cores.className = 'cores';
  snap.cpu.per_core.forEach((usage, index) => {
    const core = document.createElement('div');
    core.className = 'core';
    const label = document.createElement('span');
    label.textContent = String(index).padStart(2, '0');
    core.append(label, meter(usage, 100));
    cores.append(core);
  });
  cpu.append(readout, sub, cores);

  const mem = el('mem');
  mem.replaceChildren();
  kv(mem, 'USED', `${fmtBytes(snap.mem.used)} / ${fmtBytes(snap.mem.total)}`);
  mem.append(meter(snap.mem.used, snap.mem.total));
  const usedPct = (snap.mem.used / (snap.mem.total || 1)) * 100;
  kv(mem, 'LOAD', pct(usedPct), true);
  if (snap.mem.swap_total > 0) {
    kv(mem, 'SWAP', `${fmtBytes(snap.mem.swap_used)} / ${fmtBytes(snap.mem.swap_total)}`);
    mem.append(meter(snap.mem.swap_used, snap.mem.swap_total));
  }
  for (const disk of snap.disks.slice(0, 3)) {
    kv(mem, disk.mount, `${fmtBytes(disk.available)} free`);
  }

  const net = el('net');
  net.replaceChildren();
  if (snap.nets.length === 0) {
    kv(net, 'LINK', 'offline');
  }
  snap.nets.slice(0, 3).forEach((link) => {
    kv(net, 'IF', link.interface, true);
    kv(net, 'DOWN', fmtRate(link.rx_rate));
    kv(net, 'UP', fmtRate(link.tx_rate));
  });

  const proc = el('proc');
  proc.replaceChildren();
  const header = document.createElement('div');
  header.className = 'proc-row proc-head';
  header.innerHTML = '<span>PID</span><span>NAME</span><span>CPU</span><span>MEM</span>';
  proc.append(header);
  for (const p of snap.procs.slice(0, 14)) {
    const row = document.createElement('div');
    row.className = 'proc-row';
    const pid = document.createElement('span');
    pid.textContent = String(p.pid);
    const name = document.createElement('span');
    name.className = 'proc-name';
    name.textContent = p.name;
    name.title = p.name;
    const cpu = document.createElement('span');
    cpu.textContent = p.cpu.toFixed(1);
    const memCell = document.createElement('span');
    memCell.textContent = fmtBytes(p.mem);
    row.append(pid, name, cpu, memCell);
    proc.append(row);
  }
}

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

function fire(command: CoreCommand): void {
  send(command).catch((error) => console.warn('[core] dispatch failed', command.cmd, error));
}

// ------------------------------------------------------------------ terminal

function startTerminal(theme: TerminalTheme): Terminal {
  const term = new Terminal({
    fontFamily: theme.fontFamily,
    fontSize: theme.fontSize,
    cursorStyle: theme.cursorStyle,
    cursorBlink: true,
    theme: theme.theme,
    scrollback: 5_000,
    allowTransparency: false,
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.open(el('term'));
  fit.fit();

  const observer = new ResizeObserver(() => {
    try {
      fit.fit();
    } catch {
      // Thrown while the panel is hidden; the next resize fixes it.
    }
  });
  observer.observe(el('terminal-panel'));

  if (inTauri) {
    term.onData((data) => fire({ cmd: 'pty_input', session: SESSION, data: b64encode(data) }));
    term.onResize(({ cols, rows }) => fire({ cmd: 'pty_resize', session: SESSION, cols, rows }));
    fire({
      cmd: 'pty_open',
      session: SESSION,
      shell: null,
      cwd: null,
      cols: term.cols,
      rows: term.rows,
    });
    el('term-hint').textContent = 'local shell';
  } else {
    el('term-hint').textContent = 'demo mode (no PTY)';
    for (const line of demoTypedLines) term.writeln(line);
    term.write('\x1b[1;36mdemo>\x1b[0m ');
    let buffer = '';
    term.onData((data) => {
      if (data === '\r') {
        term.write('\r\n');
        if (buffer.trim()) term.writeln(`  (would send ${buffer.length} chars to the shell)`);
        buffer = '';
        term.write('\x1b[1;36mdemo>\x1b[0m ');
      } else if (data === '\u007f') {
        if (buffer.length > 0) {
          buffer = buffer.slice(0, -1);
          term.write('\b \b');
        }
      } else if (data >= ' ') {
        buffer += data;
        term.write(data);
      }
    });
  }

  return term;
}

function handleCoreEvent(term: Terminal, event: CoreEvent): void {
  switch (event.type) {
    case 'pty_data':
      term.write(b64decode(event.data));
      break;
    case 'pty_exit':
      term.write(`\r\n\x1b[2m[shell exited${event.code === null ? '' : ` with code ${event.code}`}]\x1b[0m\r\n`);
      break;
    case 'snapshot':
      renderSnapshot(event);
      break;
    case 'notice':
      console.info(`[core:${event.level}] ${event.message}`);
      break;
  }
}

// -------------------------------------------------------------------- chrome

function startClock(): void {
  const clock = el('clock');
  const paint = () => {
    const now = new Date();
    clock.textContent = now.toLocaleTimeString('en-GB', { hour12: false });
  };
  paint();
  setInterval(paint, 1_000);
}

async function showBoot(): Promise<void> {
  const boot = el('boot');
  const log = el('boot-log') as HTMLPreElement;
  el('shell').hidden = false;

  for (const line of demoBootLines) {
    log.textContent += `${line}\n`;
    await sleep(70 + Math.random() * 50);
  }
  await sleep(260);
  boot.classList.add('done');
  await sleep(600);
  boot.remove();
}

// ---------------------------------------------------------------------- main

async function resolveSettings(): Promise<Settings | undefined> {
  if (!inTauri) return undefined;
  try {
    return await invoke<Settings>('settings');
  } catch (error) {
    console.warn('[core] settings unavailable', error);
    return undefined;
  }
}

async function main(): Promise<void> {
  const settings = await resolveSettings();
  const themeId =
    settings?.theme ?? new URLSearchParams(location.search).get('theme') ?? 'tron';

  let termTheme: TerminalTheme;
  try {
    termTheme = await applyTheme(await loadTheme(themeId));
  } catch (error) {
    console.error(`[ui] theme "${themeId}" failed to load, falling back`, error);
    termTheme = await applyTheme(await loadTheme('tron'));
  }

  startClock();
  const boot = settings?.bootIntro === false ? Promise.resolve() : showBoot();
  const term = startTerminal(termTheme);
  await boot;

  if (inTauri) {
    const snapshot = await invoke<Snapshot | null>('snapshot').catch(() => null);
    if (snapshot) renderSnapshot(snapshot);
    await onCoreEvent((event) => handleCoreEvent(term, event));
    el('core-tag').textContent = 'CORE ONLINE';
    el('core-tag').classList.add('live');
  } else {
    renderSnapshot(demoSnapshot());
    setInterval(() => renderSnapshot(demoSnapshot()), 1_000);
    el('core-tag').textContent = 'BROWSER DEMO';
  }

  term.focus();
}

void main().catch((error) => {
  console.error('[ui] fatal', error);
  document.body.textContent = `eDEX failed to start: ${String(error)}`;
});
