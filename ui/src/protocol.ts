// Hand-written mirror of `edex_proto`.
//
// This is the one place where the Rust and TypeScript worlds are allowed to
// drift, so it is deliberately dumb and commented. A later step replaces it with
// `tauri-specta`-generated bindings; until then, changing a field in
// crates/edex-proto means changing it here too.

export interface CpuSnapshot {
  brand: string;
  cores: number;
  usage: number;
  per_core: number[];
  freq_mhz: number;
  load_avg: number[] | null;
}

export interface MemSnapshot {
  total: number;
  used: number;
  swap_total: number;
  swap_used: number;
}

export interface DiskSnapshot {
  name: string;
  mount: string;
  fs: string;
  total: number;
  available: number;
}

export interface NetSnapshot {
  interface: string;
  rx_rate: number;
  tx_rate: number;
  total_rx: number;
  total_tx: number;
  ips: string[];
}

export interface ConnEntry {
  proto: string;
  local: string;
  remote: string;
  state: string;
  pid: number;
}

export interface FsEntry {
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
  modified_ms: number | null;
  ext: string;
}

export interface DriveInfo {
  name: string;
  mount: string;
  total: number;
  available: number;
}

export interface DirListing {
  path: string;
  parent: string | null;
  entries: FsEntry[];
  drives: DriveInfo[];
}

export interface ProcSnapshot {
  pid: number;
  name: string;
  cpu: number;
  mem: number;
}

export interface Snapshot {
  ts_ms: number;
  host: string;
  os: string;
  uptime_secs: number;
  cpu: CpuSnapshot;
  mem: MemSnapshot;
  disks: DiskSnapshot[];
  nets: NetSnapshot[];
  procs: ProcSnapshot[];
}

export type NoticeLevel = 'info' | 'warn' | 'error' | 'success';

export type CoreEvent =
  | ({ type: 'snapshot' } & Snapshot)
  | { type: 'pty_data'; session: string; data: string }
  | { type: 'pty_exit'; session: string; code: number | null }
  | { type: 'notice'; level: NoticeLevel; message: string; silent: boolean };

export type CoreCommand =
  | {
      cmd: 'pty_open';
      session: string;
      shell: string | null;
      cwd: string | null;
      cols: number;
      rows: number;
    }
  | { cmd: 'pty_input'; session: string; data: string }
  | { cmd: 'pty_resize'; session: string; cols: number; rows: number }
  | { cmd: 'pty_close'; session: string }
  | { cmd: 'set_theme'; id: string };

export interface Settings {
  theme: string;
  shell: string;
  keyboard: string;
  cwd: string;
  termFontSize: number;
  audio: boolean;
  forceFullscreen: boolean;
  kiosk: boolean;
  sampleIntervalMs: number;
  topProcesses: number;
  bootIntro: boolean;
}

export interface LatencyReport {
  target: string;
  ms: number | null;
}

export interface NetLocation {
  ip: string;
  city: string;
  region: string;
  country: string;
  isp: string;
  lat: number;
  lon: number;
}

export interface NetworkInfo {
  gateway: string;
  dns: string[];
}

export interface CoreInfo {
  version: string;
  proto: number;
  dataDir: string;
}
