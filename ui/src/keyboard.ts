// On-screen keyboard, ported from the original `kb_layouts` JSON files.
//
// The old keyboard.class.js was 1238 lines because it re-implemented the whole
// layout engine (FN layer, alt-gr, shift shifting, injection into the focused
// terminal). Here it is a renderer plus a highlighter: keys light up on real
// key presses, and clicking a printable key types it into the terminal.

import { div } from './format';

export interface KeyDef {
  name?: string;
  cmd?: string;
  shift_name?: string;
  shift_cmd?: string;
  ctrl_cmd?: string;
  alt_cmd?: string;
  fn_name?: string;
  fn_cmd?: string;
}

export interface KeyboardLayout {
  row_numbers: KeyDef[];
  row_1: KeyDef[];
  row_2: KeyDef[];
  row_3: KeyDef[];
  row_space: KeyDef[];
}

const WIDE: Record<string, number> = {
  TAB: 1.5,
  CAPSLOCK: 1.8,
  'CAPS LOCK': 1.8,
  SHIFT: 2.4,
  ENTER: 2.2,
  RETURN: 2.2,
  BACKSPACE: 2,
  BCKSP: 2,
  CTRL: 1.4,
  'ALT GR': 1.4,
  ALT: 1.3,
  FN: 1.2,
};

export class KeyboardView {
  private keys = new Map<string, HTMLElement>();
  private onKey: ((cmd: string) => void) | null = null;

  constructor(private readonly host: HTMLElement) {}

  get size(): number {
    return this.keys.size;
  }

  setHandler(handler: (cmd: string) => void): void {
    this.onKey = handler;
  }

  render(layout: KeyboardLayout): void {
    this.host.replaceChildren();
    this.keys.clear();

    const rows: KeyDef[][] = [layout.row_numbers, layout.row_1, layout.row_2, layout.row_3, layout.row_space];
    for (const row of rows) {
      const rowEl = div('kb-row');
      for (const key of row) {
        rowEl.append(this.keyEl(key));
      }
      this.host.append(rowEl);
    }
  }

  private keyEl(key: KeyDef): HTMLElement {
    const label = prettyName(key.name ?? '');
    const node = document.createElement('button');
    node.className = 'kb-key';
    node.type = 'button';
    node.textContent = label;

    const width = WIDE[key.name ?? ''] ?? (label.length > 2 ? 1.4 : 1);
    node.style.flexGrow = String(width);
    node.style.flexBasis = '0';

    const id = normalize(key.name ?? key.cmd ?? '');
    if (id) this.keys.set(id, node);

    node.addEventListener('click', () => {
      const payload = key.cmd ?? key.name ?? '';
      if (!payload || payload.startsWith('ESCAPED|--')) return;
      this.flash(node);
      this.onKey?.(payload);
    });

    return node;
  }

  /** Lights a key up for a real keydown event. */
  highlight(event: KeyboardEvent): void {
    const names = eventNames(event);
    for (const name of names) {
      const node = this.keys.get(normalize(name));
      if (node) {
        this.flash(node);
        return;
      }
    }
  }

  private flash(node: HTMLElement): void {
    node.classList.add('pressed');
    window.setTimeout(() => node.classList.remove('pressed'), 110);
  }
}

/** `ESCAPED|-- ICON: ARROW_LEFT` -> `←` */
function prettyName(raw: string): string {
  if (!raw) return '';
  const icon = raw.match(/ICON: ([A-Z_]+)/);
  if (icon) {
    const map: Record<string, string> = {
      ARROW_LEFT: '←',
      ARROW_RIGHT: '→',
      ARROW_UP: '↑',
      ARROW_DOWN: '↓',
      SHIFT: '⇧',
      ENTER: '⏎',
      BACKSPACE: '⌫',
      TAB: '⇥',
    };
    return map[icon[1]] ?? '·';
  }
  return raw.replace('ESCAPED|-- ', '');
}

function normalize(name: string): string {
  return name.trim().toUpperCase().replace(/\s+/g, ' ');
}

function eventNames(event: KeyboardEvent): string[] {
  const names: string[] = [];
  const key = event.key;
  if (key === ' ') names.push('SPACE', '');
  if (key === 'Escape') names.push('ESC', 'ESCAPE');
  if (key === 'ArrowLeft') names.push('ARROW_LEFT');
  if (key === 'ArrowRight') names.push('ARROW_RIGHT');
  if (key === 'ArrowUp') names.push('ARROW_UP');
  if (key === 'ArrowDown') names.push('ARROW_DOWN');
  if (key === 'Backspace') names.push('BACKSPACE');
  if (key === 'Enter') names.push('ENTER');
  if (key === 'Tab') names.push('TAB');
  if (key === 'CapsLock') names.push('CAPSLOCK');
  if (key === 'Shift') names.push('SHIFT');
  if (key === 'Control') names.push('CTRL');
  if (key === 'Alt') names.push('ALT');
  names.push(key.length === 1 ? key.toUpperCase() : key.toUpperCase());
  return names;
}
