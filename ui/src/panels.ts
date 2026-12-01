// Dashboard panels: everything driven by `Snapshot` plus the socket table.
// Each render replaces its container's children; at 1 Hz with a few dozen nodes
// that is cheaper than diffing and immune to stale-state bugs.

import { div, el, fmtBytes, fmtRate, fmtUptime, kv, meter, pct } from './format';
import type { ConnEntry, LatencyReport, NetLocation, NetworkInfo, Snapshot } from './protocol';

/// Connectivity + location state. Kept here so the 1 Hz snapshot repaint can
/// fold them into the network panel without another timer writing to the DOM.
let latency: LatencyReport[] = [];
let location: NetLocation | null = null;
let netInfo: NetworkInfo | null = null;

export function setLatency(reports: LatencyReport[]): void {
  latency = reports;
}

export function setLocation(value: NetLocation | null): void {
  location = value;
}

export function setNetworkInfo(value: NetworkInfo | null): void {
  netInfo = value;
}

/// Screenshot aid: `?host=NAME` replaces the machine name in the UI so a real
/// capture can be published without exposing the hostname. Same idea as the
/// `?theme=` override.
const HOST_OVERRIDE = new URLSearchParams(window.location.search).get('host');

export function renderSnapshot(snap: Snapshot): void {
  const host = HOST_OVERRIDE ?? snap.host;
  el('host').textContent = host;
  el('uptime').textContent = `UP ${fmtUptime(snap.uptime_secs)}`;
  renderSystem(snap);
  renderHardware(snap);
  renderCpu(snap);
  renderMemory(snap);
  renderProcesses(snap);
  renderNetwork(snap);
}

function renderSystem(snap: Snapshot): void {
  const box = el('sys');
  box.replaceChildren();
  kv(box, 'HOST', HOST_OVERRIDE ?? snap.host);
  kv(box, 'OS', snap.os);
  kv(box, 'ARCH', navigator.platform || '--');
  kv(box, 'UPTIME', fmtUptime(snap.uptime_secs));
  kv(box, 'CORES', String(snap.cpu.cores));
}

function renderHardware(snap: Snapshot): void {
  const box = el('hw');
  box.replaceChildren();
  kv(box, 'CPU', snap.cpu.brand || 'unknown');
  kv(box, 'CLOCK', `${snap.cpu.freq_mhz} MHz`);
  kv(
    box,
    'LOAD',
    snap.cpu.load_avg ? snap.cpu.load_avg.map((n) => n.toFixed(2)).join(' ') : 'n/a',
  );
  for (const disk of snap.disks.slice(0, 4)) {
    const used = disk.total - disk.available;
    kv(box, disk.mount, `${fmtBytes(used)} / ${fmtBytes(disk.total)}`);
    box.append(meter(used, disk.total));
  }
}

function renderCpu(snap: Snapshot): void {
  const box = el('cpu');
  box.replaceChildren();

  const readout = div('readout', pct(snap.cpu.usage));
  const sub = div('readout-sub', `${snap.cpu.cores} logical cores`);
  const cores = div('cores');

  snap.cpu.per_core.forEach((usage, index) => {
    const core = div('core');
    const label = document.createElement('span');
    label.textContent = String(index).padStart(2, '0');
    core.append(label, meter(usage, 100));
    cores.append(core);
  });

  box.append(readout, sub, cores);
  el('cpu-hint').textContent = `${snap.cpu.freq_mhz} MHz`;
}

function renderMemory(snap: Snapshot): void {
  const box = el('mem');
  box.replaceChildren();
  kv(box, 'USED', `${fmtBytes(snap.mem.used)} / ${fmtBytes(snap.mem.total)}`, true);
  box.append(meter(snap.mem.used, snap.mem.total));
  if (snap.mem.swap_total > 0) {
    kv(box, 'SWAP', `${fmtBytes(snap.mem.swap_used)} / ${fmtBytes(snap.mem.swap_total)}`);
    box.append(meter(snap.mem.swap_used, snap.mem.swap_total));
  }
}

function renderProcesses(snap: Snapshot): void {
  const box = el('proc');
  box.replaceChildren();
  const head = div('proc-row proc-head');
  head.innerHTML = '<span>PID</span><span>NAME</span><span>CPU</span><span>MEM</span>';
  box.append(head);

  for (const p of snap.procs.slice(0, 12)) {
    const row = div('proc-row');
    const pid = document.createElement('span');
    pid.textContent = String(p.pid);
    const name = document.createElement('span');
    name.className = 'proc-name';
    name.textContent = p.name;
    name.title = p.name;
    const cpu = document.createElement('span');
    cpu.textContent = p.cpu.toFixed(1);
    const mem = document.createElement('span');
    mem.textContent = fmtBytes(p.mem);
    row.append(pid, name, cpu, mem);
    box.append(row);
  }
}

function renderNetwork(snap: Snapshot): void {
  const box = el('net');
  box.replaceChildren();

  const active = snap.nets.filter((n) => !/loopback/i.test(n.interface));
  const shown = (active.length > 0 ? active : snap.nets).slice(0, 2);

  if (shown.length === 0) {
    kv(box, 'LINK', 'offline');
    return;
  }

  for (const link of shown) {
    kv(box, 'IF', link.interface, true);
    if (link.ips.length > 0) kv(box, 'IP', link.ips[0]);
    kv(box, 'DOWN', fmtRate(link.rx_rate));
    kv(box, 'UP', fmtRate(link.tx_rate));
  }

  if (latency.length > 0) {
    const answered = latency.filter((report) => report.ms !== null);
    const fastest = answered.reduce<LatencyReport | null>(
      (best, report) => (best === null || (report.ms ?? Infinity) < (best.ms ?? Infinity) ? report : best),
      null,
    );
    const loss = Math.round(((latency.length - answered.length) / latency.length) * 100);
    kv(box, 'PING', fastest ? `${fastest.ms} ms · ${fastest.target}` : 'unreachable', fastest !== null);
    kv(box, 'LOSS', `${loss}%`, loss === 0);
  }

  if (netInfo?.gateway) kv(box, 'GATEWAY', netInfo.gateway);
  if (netInfo && netInfo.dns.length > 0) kv(box, 'DNS', netInfo.dns.slice(0, 2).join(' '));

  if (location) {
    const where = [location.city, location.country].filter(Boolean).join(', ');
    kv(box, 'LOC', where || location.ip, true);
    if (location.isp) kv(box, 'ISP', location.isp);
  }

  el('net-hint').textContent = shown[0].interface;
}

/** Socket table under the interfaces. */
export function renderConnections(rows: ConnEntry[]): void {
  const box = el('conns');
  if (!box) return;
  box.replaceChildren();

  const head = div('conn-row conn-head');
  head.innerHTML = '<span>PROTO</span><span>LOCAL</span><span>REMOTE</span><span>STATE</span><span>PID</span>';
  box.append(head);

  if (rows.length === 0) {
    box.append(div('conn-empty', 'no sockets visible'));
    return;
  }

  for (const row of rows.slice(0, 10)) {
    const line = div('conn-row');
    for (const value of [row.proto, row.local, row.remote, row.state, String(row.pid)]) {
      const cell = document.createElement('span');
      cell.textContent = value;
      cell.title = value;
      line.append(cell);
    }
    box.append(line);
  }
}
