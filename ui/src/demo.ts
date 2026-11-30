// Demo backend for `npm run dev` in a plain browser: no Rust, no PTY, but every
// panel still has data to lay out against.

import type { ConnEntry, DirListing, FsEntry, Snapshot } from './protocol';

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
      usage: perCore.reduce((a, b) => a + b, 0) / CORES,
      per_core: perCore,
      freq_mhz: 3600,
      load_avg: [0.42, 0.36, 0.31],
    },
    mem: { total, used, swap_total: 8 * 1024 ** 3, swap_used: 0.9 * 1024 ** 3 },
    disks: [
      { name: 'C:', mount: 'C:\\', fs: 'NTFS', total: 512 * 1024 ** 3, available: 173 * 1024 ** 3 },
      { name: 'D:', mount: 'D:\\', fs: 'NTFS', total: 2 * 1024 ** 4, available: 0.6 * 1024 ** 4 },
    ],
    nets: [
      {
        interface: 'Ethernet',
        rx_rate: (2.4 + Math.random()) * 1024 ** 2,
        tx_rate: (0.6 + Math.random() * 0.4) * 1024 ** 2,
        total_rx: 812 * 1024 ** 3,
        total_tx: 194 * 1024 ** 3,
        ips: ['192.168.1.24/24', 'fe80::1c2b/64'],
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

const DEMO_FILES: FsEntry[] = [
  { name: 'assets', path: 'C:\\demo\\assets', is_dir: true, size: 0, modified_ms: Date.now() - 3_600_000, ext: '' },
  { name: 'docs', path: 'C:\\demo\\docs', is_dir: true, size: 0, modified_ms: Date.now() - 7_200_000, ext: '' },
  { name: 'src', path: 'C:\\demo\\src', is_dir: true, size: 0, modified_ms: Date.now() - 600_000, ext: '' },
  { name: 'README.md', path: 'C:\\demo\\README.md', is_dir: false, size: 4_312, modified_ms: Date.now() - 900_000, ext: 'md' },
  { name: 'architecture.pdf', path: 'C:\\demo\\architecture.pdf', is_dir: false, size: 2_411_223, modified_ms: Date.now() - 86_400_000, ext: 'pdf' },
  { name: 'demo-reel.mp4', path: 'C:\\demo\\demo-reel.mp4', is_dir: false, size: 41_223_112, modified_ms: Date.now() - 172_800_000, ext: 'mp4' },
  { name: 'theme-song.wav', path: 'C:\\demo\\theme-song.wav', is_dir: false, size: 8_112_233, modified_ms: Date.now() - 172_800_000, ext: 'wav' },
  { name: 'boot.log', path: 'C:\\demo\\boot.log', is_dir: false, size: 12_001, modified_ms: Date.now() - 60_000, ext: 'log' },
];

const DEMO_DRIVES = [
  { name: 'C:', mount: 'C:\\', total: 512 * 1024 ** 3, available: 173 * 1024 ** 3 },
  { name: 'D:', mount: 'D:\\', total: 2 * 1024 ** 4, available: 0.6 * 1024 ** 4 },
];

export function demoListing(path?: string): DirListing {
  return {
    path: path ?? 'C:\\demo',
    parent: path && path !== 'C:\\demo' ? 'C:\\demo' : 'C:\\',
    entries: DEMO_FILES,
    drives: DEMO_DRIVES,
  };
}

export function demoText(path: string): string {
  return [
    `# demo preview of ${path}`,
    '',
    'The browser build has no filesystem access, so this is generated text.',
    'Run `cargo run -p edex-desktop` to read real files.',
    '',
    ...Array.from({ length: 24 }, (_, i) => `line ${String(i + 1).padStart(3, '0')} · lorem ipsum dolor sit amet`),
  ].join('\n');
}

export function demoConnections(): ConnEntry[] {
  return [
    { proto: 'TCP', local: '0.0.0.0:135', remote: '0.0.0.0:0', state: 'LISTENING', pid: 1016 },
    { proto: 'TCP', local: '0.0.0.0:445', remote: '0.0.0.0:0', state: 'LISTENING', pid: 4 },
    { proto: 'TCP', local: '127.0.0.1:5173', remote: '0.0.0.0:0', state: 'LISTENING', pid: 8812 },
    { proto: 'TCP', local: '192.168.1.24:53111', remote: '20.190.151.4:443', state: 'ESTABLISHED', pid: 9876 },
    { proto: 'UDP', local: '0.0.0.0:500', remote: '*:*', state: '-', pid: 1016 },
    { proto: 'UDP', local: '127.0.0.1:1900', remote: '*:*', state: '-', pid: 3256 },
  ];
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
