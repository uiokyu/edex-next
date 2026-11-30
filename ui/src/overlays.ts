// Overlays: PDF reader, media player, text preview, fuzzy finder, theme picker.
//
// One overlay at a time, Esc closes, the header carries the title and a close
// button. PDF.js is only imported by this module so the main bundle stays lean
// until the first PDF is opened.

import * as pdfjsLib from 'pdfjs-dist';
import workerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url';

import { api } from './api';
import { div } from './format';
import type { FsEntry, Settings } from './protocol';

pdfjsLib.GlobalWorkerOptions.workerSrc = workerUrl;

interface OverlayHandle {
  close: () => void;
}

let active: OverlayHandle | null = null;

const root = (): HTMLElement => {
  let node = document.getElementById('overlay-root');
  if (!node) {
    node = document.createElement('div');
    node.id = 'overlay-root';
    document.body.append(node);
  }
  return node;
};

function basename(path: string): string {
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

function frame(title: string, className: string): { body: HTMLElement; close: () => void } {
  closeOverlay();

  const section = document.createElement('section');
  section.className = `overlay ${className}`;

  const header = document.createElement('header');
  const heading = document.createElement('h3');
  heading.textContent = title;
  const closeButton = document.createElement('button');
  closeButton.type = 'button';
  closeButton.className = 'overlay-close';
  closeButton.textContent = '×';
  closeButton.title = 'close (Esc)';
  header.append(heading, closeButton);

  const body = div('overlay-body');
  section.append(header, body);
  root().append(section);

  const close = () => {
    section.remove();
    if (active?.close === close) active = null;
  };
  closeButton.addEventListener('click', close);
  active = { close };

  requestAnimationFrame(() => section.classList.add('open'));
  return { body, close };
}

export function closeOverlay(): void {
  active?.close();
}

export function overlayOpen(): boolean {
  return active !== null;
}

// ------------------------------------------------------------------ media

const AUDIO = new Set(['mp3', 'wav', 'flac', 'ogg', 'm4a', 'aac']);

export function openMedia(path: string, ext: string): void {
  const { body } = frame(basename(path), 'overlay-media');
  const source = api.fileUrl(path);

  const media = document.createElement(AUDIO.has(ext) ? 'audio' : 'video');
  media.src = source;
  media.controls = true;
  media.autoplay = true;
  media.className = 'media-player';
  body.append(media);

  const info = div('overlay-note', path);
  body.append(info);
}

// -------------------------------------------------------------------- text

export async function openText(path: string): Promise<void> {
  const { body } = frame(basename(path), 'overlay-text');
  const pre = document.createElement('pre');
  pre.className = 'text-preview';
  pre.textContent = 'loading…';
  body.append(pre);

  try {
    pre.textContent = await api.fsRead(path);
  } catch (error) {
    pre.textContent = `cannot read file: ${String(error)}`;
  }
}

// --------------------------------------------------------------------- pdf

export async function openPdf(path: string): Promise<void> {
  const { body } = frame(basename(path), 'overlay-pdf');
  const status = div('overlay-note', 'loading pdf…');
  body.append(status);

  try {
    const doc = await pdfjsLib.getDocument({ url: api.fileUrl(path) }).promise;
    status.textContent = `${doc.numPages} page(s)`;

    const pages = Math.min(doc.numPages, 40);
    for (let index = 1; index <= pages; index += 1) {
      const page = await doc.getPage(index);
      const viewport = page.getViewport({ scale: 1.35 });
      const canvas = document.createElement('canvas');
      canvas.className = 'pdf-page';
      canvas.width = Math.floor(viewport.width);
      canvas.height = Math.floor(viewport.height);
      body.append(canvas);

      const context = canvas.getContext('2d');
      if (context) await page.render({ canvasContext: context, viewport }).promise;
    }
    if (doc.numPages > pages) {
      body.append(div('overlay-note', `showing the first ${pages} pages of ${doc.numPages}`));
    }
  } catch (error) {
    status.textContent = `pdf failed: ${String(error)}`;
  }
}

// ------------------------------------------------------------------ finder

interface Scored {
  entry: FsEntry;
  score: number;
}

/** Subsequence match with a bonus for consecutive runs, case-insensitive. */
function fuzzyScore(query: string, text: string): number {
  if (query.length === 0) return 1;
  const q = query.toLowerCase();
  const t = text.toLowerCase();
  let qi = 0;
  let score = 0;
  let run = 0;
  for (let ti = 0; ti < t.length && qi < q.length; ti += 1) {
    if (t[ti] === q[qi]) {
      qi += 1;
      run += 1;
      score += 6 + run * 2;
      if (ti === 0 || /[\\/._-]/.test(t[ti - 1])) score += 8;
    } else {
      run = 0;
    }
  }
  return qi === q.length ? score : -1;
}

export interface FinderActions {
  onFile(entry: FsEntry): void;
  onDir(entry: FsEntry): void;
}

export function openFinder(entries: FsEntry[], actions: FinderActions): void {
  const { body } = frame('FIND', 'overlay-finder');

  const input = document.createElement('input');
  input.type = 'text';
  input.placeholder = 'type to filter this directory — ↑ ↓ to move, Enter to open';
  input.className = 'finder-input';
  const list = div('finder-list');
  body.append(input, list);

  let selected = 0;
  let results: FsEntry[] = entries;

  const paint = () => {
    list.replaceChildren();
    results.slice(0, 60).forEach((entry, index) => {
      const row = document.createElement('button');
      row.type = 'button';
      row.className = index === selected ? 'finder-row active' : 'finder-row';
      const name = document.createElement('span');
      name.textContent = entry.name;
      const meta = document.createElement('span');
      meta.className = 'finder-meta';
      meta.textContent = entry.is_dir ? 'DIR' : entry.ext.toUpperCase() || 'FILE';
      row.append(name, meta);
      row.addEventListener('click', () => choose(entry));
      row.addEventListener('mousemove', () => {
        selected = index;
        paint();
      });
      list.append(row);
    });
    if (results.length === 0) list.append(div('fs-empty', 'no match'));
  };

  const choose = (entry: FsEntry) => {
    closeOverlay();
    if (entry.is_dir) actions.onDir(entry);
    else actions.onFile(entry);
  };

  const filter = () => {
    const query = input.value.trim();
    if (query === '') {
      results = [...entries].sort((a, b) => Number(b.is_dir) - Number(a.is_dir));
    } else {
      const scored: Scored[] = [];
      for (const entry of entries) {
        const score = fuzzyScore(query, entry.name);
        if (score >= 0) scored.push({ entry, score });
      }
      scored.sort((a, b) => b.score - a.score || a.entry.name.localeCompare(b.entry.name));
      results = scored.map((item) => item.entry);
    }
    selected = 0;
    paint();
  };

  input.addEventListener('input', filter);
  input.addEventListener('keydown', (event) => {
    if (event.key === 'ArrowDown') {
      selected = Math.min(selected + 1, Math.min(results.length, 60) - 1);
      paint();
      event.preventDefault();
    } else if (event.key === 'ArrowUp') {
      selected = Math.max(selected - 1, 0);
      paint();
      event.preventDefault();
    } else if (event.key === 'Enter') {
      const entry = results[selected];
      if (entry) choose(entry);
      event.preventDefault();
    }
  });

  filter();
  window.setTimeout(() => input.focus(), 30);
}

// ------------------------------------------------------------------ settings

export interface SettingsChoices {
  themes: string[];
  keyboards: string[];
}

function labelled(label: string, control: HTMLElement): HTMLElement {
  const row = div('settings-row');
  const caption = document.createElement('label');
  caption.textContent = label;
  row.append(caption, control);
  return row;
}

function selectInput(options: string[], value: string): HTMLSelectElement {
  const select = document.createElement('select');
  select.className = 'settings-input';
  for (const option of options) {
    const node = document.createElement('option');
    node.value = option;
    node.textContent = option;
    if (option === value) node.selected = true;
    select.append(node);
  }
  return select;
}

function textInput(value: string): HTMLInputElement {
  const input = document.createElement('input');
  input.type = 'text';
  input.className = 'settings-input';
  input.value = value;
  return input;
}

function numberInput(value: number, min: number, max: number): HTMLInputElement {
  const input = document.createElement('input');
  input.type = 'number';
  input.className = 'settings-input';
  input.value = String(value);
  input.min = String(min);
  input.max = String(max);
  return input;
}

function checkInput(checked: boolean): HTMLInputElement {
  const input = document.createElement('input');
  input.type = 'checkbox';
  input.checked = checked;
  return input;
}

export function openSettings(
  current: Settings,
  choices: SettingsChoices,
  onApply: (next: Settings) => void | Promise<void>,
): void {
  const { body } = frame('SETTINGS', 'overlay-settings');

  const form = div('settings-form');
  const theme = selectInput(choices.themes, current.theme);
  const keyboard = selectInput(choices.keyboards, current.keyboard);
  const shell = textInput(current.shell);
  const cwd = textInput(current.cwd);
  const fontSize = numberInput(current.termFontSize, 8, 40);
  const interval = numberInput(current.sampleIntervalMs, 250, 10_000);
  const topProcesses = numberInput(current.topProcesses, 1, 512);
  const audio = checkInput(current.audio);
  const fullscreen = checkInput(current.forceFullscreen);
  const boot = checkInput(current.bootIntro);

  form.append(
    labelled('THEME', theme),
    labelled('KEYBOARD', keyboard),
    labelled('SHELL', shell),
    labelled('WORKDIR', cwd),
    labelled('FONT SIZE', fontSize),
    labelled('SAMPLE (ms)', interval),
    labelled('PROCESSES', topProcesses),
    labelled('AUDIO', audio),
    labelled('FULLSCREEN', fullscreen),
    labelled('BOOT INTRO', boot),
  );

  const actions = div('settings-actions');
  const cancel = document.createElement('button');
  cancel.type = 'button';
  cancel.className = 'settings-button';
  cancel.textContent = 'CANCEL';
  cancel.addEventListener('click', closeOverlay);

  const save = document.createElement('button');
  save.type = 'button';
  save.className = 'settings-button primary';
  save.textContent = 'SAVE';
  save.addEventListener('click', () => {
    const next: Settings = {
      ...current,
      theme: theme.value,
      keyboard: keyboard.value,
      shell: shell.value.trim(),
      cwd: cwd.value.trim(),
      termFontSize: Number(fontSize.value),
      sampleIntervalMs: Number(interval.value),
      topProcesses: Number(topProcesses.value),
      audio: audio.checked,
      forceFullscreen: fullscreen.checked,
      bootIntro: boot.checked,
    };
    closeOverlay();
    void onApply(next);
  });

  actions.append(cancel, save);
  form.append(actions);
  body.append(form);
}

// ------------------------------------------------------------------ themes

export async function openThemes(current: string, onPick: (id: string) => void): Promise<void> {
  const { body } = frame('THEMES', 'overlay-themes');

  let ids: string[] = [];
  try {
    const response = await fetch('assets/themes/index.json');
    ids = (await response.json()) as string[];
  } catch {
    ids = [current];
  }

  const grid = div('theme-grid');
  for (const id of ids) {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = id === current ? 'theme-chip active' : 'theme-chip';
    button.textContent = id;
    button.addEventListener('click', () => {
      closeOverlay();
      onPick(id);
    });
    grid.append(button);
  }
  body.append(grid);
}

export { basename };
