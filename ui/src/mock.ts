// Demo data for `npm run dev` in a plain browser.
//
// Keeping the UI runnable without the Rust core is not a gimmick: layout work
// should not require a 10-minute cargo build, and a designer should be able to
// open localhost:5173 and see the real CSS.

import type { Snapshot } from './protocol';

const CORES = 8;
let tick = 0;

function wave(phase: number, spread: number): number {
  return 50 + Math.sin(phase) * spread;
}

export function demoSnapshot(): Snapshot {
  tick += 1;
  const perCore = Array.from({ length: CORES }, (_, i) =>
    Math.max(1, wave(tick / 3 + i * 0.9, 35) + Math.random() * 8),
  );
  const usage = perCore.reduce((a, b) => a + b, 0) / CORES;
  const total = 32 * 1024 ** 3;
  const used = 13.4 * 1024 ** 3 + Math.sin(tick / 5) * 0.6 * 1024 ** 3;

  return {
    ts_ms: Date.now(),
    host: 'EDEX-DEMO',
    os: 'Windows (demo)',
    uptime_secs: 3 * 86_400 + tick * 60,
    cpu: {
      brand: 'Demo Core i9 @ 3.60GHz',
      cores: CORES,
      usage,
      per_core: perCore,
      freq_mhz: 3600,
      load_avg: [0.42, 0.36, 0.31],
    },
    mem: { total, used, swap_total: 8 * 1024 ** 3, swap_used: 0.9 * 1024 ** 3 },
    disks: [
      { name: 'C:', mount: 'C:\\', fs: 'NTFS', total: 512 * 1024 ** 3, available: 173 * 1024 ** 3 },
    ],
    nets: [
      {
        interface: 'Ethernet',
        rx_rate: (2.4 + Math.random()) * 1024 ** 2,
        tx_rate: (0.6 + Math.random() * 0.4) * 1024 ** 2,
        total_rx: 812 * 1024 ** 3,
        total_tx: 194 * 1024 ** 3,
      },
    ],
    procs: [
      { pid: 4120, name: 'edex-desktop.exe', cpu: 6.2, mem: 96 * 1024 ** 2 },
      { pid: 1888, name: 'msedge.exe', cpu: 4.1, mem: 412 * 1024 ** 2 },
      { pid: 736, name: 'explorer.exe', cpu: 2.4, mem: 88 * 1024 ** 2 },
      { pid: 2104, name: 'rustc.exe', cpu: 1.8, mem: 233 * 1024 ** 2 },
      { pid: 512, name: 'lsass.exe', cpu: 0.9, mem: 21 * 1024 ** 2 },
      { pid: 3300, name: 'Code.exe', cpu: 0.7, mem: 640 * 1024 ** 2 },
    ],
  };
}

export const demoBootLines = [
  'eDEX bootstrap v0.1.0 (rust core)',
  '> probing webview host ......... browser demo mode',
  '> loading assets ............... 21 themes, 4 fonts',
  '> spawning sampler ............. 1 Hz',
  '> terminal backend ............. mock',
  'READY',
];

export const demoTypedLines = [
  'eDEX-UI / demo terminal',
  'No PTY in the browser: type anything to see local echo.',
  '',
];
