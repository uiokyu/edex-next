// File manager panel: one directory at a time, drives on top, no recursion.

import { api } from './api';
import { div } from './format';
import type { DirListing, FsEntry } from './protocol';

const ICONS: Record<string, string> = {
  dir: '▸',
  code: '⟨⟩',
  image: '▧',
  audio: '♪',
  video: '▶',
  pdf: '▤',
  archive: '▩',
  text: '≡',
  exec: '⚙',
};

const BY_EXT: Record<string, keyof typeof ICONS> = {
  ts: 'code', tsx: 'code', js: 'code', jsx: 'code', rs: 'code', py: 'code',
  go: 'code', c: 'code', h: 'code', cpp: 'code', hpp: 'code', cs: 'code',
  java: 'code', kt: 'code', rb: 'code', php: 'code', vue: 'code', svelte: 'code',
  html: 'code', css: 'code', scss: 'code', json: 'code', toml: 'code', yaml: 'code',
  yml: 'code', xml: 'code', md: 'text', txt: 'text', log: 'text', csv: 'text',
  png: 'image', jpg: 'image', jpeg: 'image', gif: 'image', webp: 'image',
  svg: 'image', bmp: 'image', ico: 'image',
  mp3: 'audio', wav: 'audio', flac: 'audio', ogg: 'audio', m4a: 'audio',
  mp4: 'video', mkv: 'video', webm: 'video', mov: 'video', avi: 'video',
  pdf: 'pdf', zip: 'archive', rar: 'archive', '7z': 'archive', tar: 'archive',
  gz: 'archive', xz: 'archive', bz2: 'archive',
  exe: 'exec', msi: 'exec', bat: 'exec', ps1: 'exec', sh: 'exec', cmd: 'exec',
};

export interface FileHandlers {
  open(entry: FsEntry): void;
  system(entry: FsEntry): void;
}

export class FilePanel {
  private listing: DirListing | null = null;
  private loading = false;

  constructor(private readonly host: HTMLElement, private readonly handlers: FileHandlers) {}

  get current(): DirListing | null {
    return this.listing;
  }

  async load(path?: string): Promise<void> {
    if (this.loading) return;
    this.loading = true;
    try {
      const listing = await api.fsList(path);
      this.listing = listing;
      this.render();
    } catch (error) {
      this.renderError(String(error));
    } finally {
      this.loading = false;
    }
  }

  /** Re-renders the last listing (used after the theme changes). */
  refresh(): void {
    if (this.listing) this.render();
  }

  private renderError(message: string): void {
    this.host.replaceChildren(div('fs-empty', message));
  }

  private render(): void {
    const listing = this.listing;
    if (!listing) return;

    this.host.replaceChildren();

    const crumbs = div('fs-crumbs');
    const up = document.createElement('button');
    up.className = 'fs-up';
    up.textContent = '↑';
    up.title = 'parent directory';
    up.disabled = !listing.parent;
    up.addEventListener('click', () => {
      if (listing.parent) void this.load(listing.parent);
    });
    const pathLabel = div('fs-path', listing.path);
    pathLabel.title = listing.path;
    crumbs.append(up, pathLabel);
    this.host.append(crumbs);

    const drives = div('fs-drives');
    const home = document.createElement('button');
    home.className = 'chip';
    home.textContent = 'HOME';
    home.addEventListener('click', () => void this.load());
    drives.append(home);
    for (const drive of listing.drives.slice(0, 4)) {
      const chip = document.createElement('button');
      chip.className = 'chip';
      chip.textContent = drive.mount.replace(/\\$/, '');
      chip.title = `${drive.mount} — ${Math.round((drive.available / (drive.total || 1)) * 100)}% free`;
      chip.addEventListener('click', () => void this.load(drive.mount));
      drives.append(chip);
    }
    this.host.append(drives);

    const list = div('fs-list');
    for (const entry of listing.entries.slice(0, 400)) {
      list.append(this.row(entry));
    }
    if (listing.entries.length === 0) {
      list.append(div('fs-empty', 'empty directory'));
    }
    this.host.append(list);
  }

  private row(entry: FsEntry): HTMLButtonElement {
    const row = document.createElement('button');
    row.className = entry.is_dir ? 'fs-row is-dir' : 'fs-row';
    row.title = entry.path;

    const kind = entry.is_dir ? 'dir' : BY_EXT[entry.ext] ?? 'text';
    const icon = document.createElement('span');
    icon.className = `fs-icon icon-${kind}`;
    icon.textContent = ICONS[kind] ?? '·';

    const name = document.createElement('span');
    name.className = 'fs-name';
    name.textContent = entry.name;

    const size = document.createElement('span');
    size.className = 'fs-size';
    size.textContent = entry.is_dir ? '' : humanSize(entry.size);

    row.append(icon, name, size);

    row.addEventListener('click', () => {
      if (entry.is_dir) void this.load(entry.path);
      else this.handlers.open(entry);
    });
    row.addEventListener('dblclick', () => {
      if (!entry.is_dir) this.handlers.system(entry);
    });
    return row;
  }
}

function humanSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ['K', 'M', 'G', 'T'];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value < 10 ? value.toFixed(1) : Math.round(value)}${units[unit]}`;
}
