// Small formatting helpers shared by every panel.

export function fmtBytes(bytes: number): string {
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

export const fmtRate = (bytesPerSecond: number): string => `${fmtBytes(bytesPerSecond)}/s`;

export function fmtUptime(seconds: number): string {
  const d = Math.floor(seconds / 86_400);
  const h = Math.floor((seconds % 86_400) / 3_600);
  const m = Math.floor((seconds % 3_600) / 60);
  return d > 0 ? `${d}d ${h}h ${m}m` : `${h}h ${m}m`;
}

export const pct = (value: number): string =>
  `${Math.min(100, Math.max(0, value)).toFixed(1)}%`;

export function fmtDate(ms: number | null): string {
  if (!ms) return '--';
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function el<T extends HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error(`missing element #${id}`);
  return node as T;
}

export function div(className: string, text?: string): HTMLDivElement {
  const node = document.createElement('div');
  node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

/** key/value row used by every panel. */
export function kv(parent: HTMLElement, key: string, value: string, emphasis = false): void {
  const row = div('kv');
  const k = document.createElement('span');
  k.className = 'k';
  k.textContent = key;
  const v = document.createElement('span');
  v.className = emphasis ? 'v strong' : 'v';
  v.textContent = value;
  v.title = value;
  row.append(k, v);
  parent.append(row);
}

export function meter(value: number, max: number): HTMLElement {
  const wrap = div('meter');
  const fill = document.createElement('span');
  fill.style.width = `${Math.min(100, Math.max(0, (value / (max || 1)) * 100))}%`;
  wrap.append(fill);
  return wrap;
}
