// Five terminals, like the original, but each tab owns a real xterm instance and
// its own PTY session — switching tabs must not mix scrollback or cursor state.
//
// The old implementation multiplexed one `pre` per tab over websockets; here a
// tab is a DOM host + Terminal + FitAddon. Hidden hosts report a zero size, so
// `fit()` is only trusted on activation.

import { FitAddon } from '@xterm/addon-fit';
import { Terminal } from '@xterm/xterm';

import type { TerminalTheme } from './theme';

export interface TerminalTab {
  id: string;
  label: string;
  terminal: Terminal;
  fit: FitAddon;
  host: HTMLDivElement;
  button: HTMLButtonElement;
  started: boolean;
  received: boolean;
}

export class TerminalTabs {
  private tabs: TerminalTab[] = [];
  private active = 0;
  private dataHandler: ((id: string, data: string) => void) | null = null;
  private resizeHandler: ((id: string, cols: number, rows: number) => void) | null = null;
  private startHandler: ((id: string, cols: number, rows: number) => void) | null = null;

  constructor(
    private readonly bar: HTMLElement,
    private readonly root: HTMLElement,
    private readonly theme: TerminalTheme,
    private readonly prefix: string,
  ) {}

  get activeId(): string {
    return this.tabs[this.active]?.id ?? '';
  }

  get activeTab(): TerminalTab | undefined {
    return this.tabs[this.active];
  }

  get count(): number {
    return this.tabs.length;
  }

  onData(handler: (id: string, data: string) => void): void {
    this.dataHandler = handler;
  }

  onResize(handler: (id: string, cols: number, rows: number) => void): void {
    this.resizeHandler = handler;
  }

  /** Called the first time a tab becomes visible, so PTYs start lazily. */
  onStart(handler: (id: string, cols: number, rows: number) => void): void {
    this.startHandler = handler;
  }

  mount(labels: string[]): void {
    this.bar.replaceChildren();
    this.root.replaceChildren();

    labels.forEach((label, index) => {
      const id = `${this.prefix}-${index}`;

      const button = document.createElement('button');
      button.type = 'button';
      button.className = 'term-tab';
      button.textContent = label;
      button.addEventListener('click', () => this.activate(index));
      this.bar.append(button);

      const host = document.createElement('div');
      host.className = 'term-host';
      host.hidden = true;
      this.root.append(host);

      const terminal = new Terminal({
        fontFamily: this.theme.fontFamily,
        fontSize: this.theme.fontSize,
        cursorStyle: this.theme.cursorStyle,
        cursorBlink: true,
        theme: this.theme.theme,
        scrollback: 5_000,
        allowTransparency: false,
      });
      const fit = new FitAddon();
      terminal.loadAddon(fit);
      terminal.open(host);
      terminal.onData((data) => this.dataHandler?.(id, data));
      terminal.onResize(({ cols, rows }) => this.resizeHandler?.(id, cols, rows));

      this.tabs.push({ id, label, terminal, fit, host, button, started: false, received: false });
    });

    this.activate(0);
  }

  activate(index: number): void {
    const tab = this.tabs[index];
    if (!tab) return;

    this.tabs.forEach((entry, i) => {
      const active = i === index;
      entry.host.hidden = !active;
      entry.button.classList.toggle('active', active);
    });

    this.active = index;
    // Hidden terminals measure as 0x0; fitting on activation is the only point
    // where the size is trustworthy.
    requestAnimationFrame(() => {
      try {
        tab.fit.fit();
      } catch {
        // The panel can still be collapsed during boot; the next resize settles it.
      }
      tab.terminal.focus();
      if (!tab.started) {
        tab.started = true;
        this.startHandler?.(tab.id, tab.terminal.cols, tab.terminal.rows);
      }
    });
  }

  write(id: string, data: Uint8Array): void {
    const tab = this.tabs.find((entry) => entry.id === id);
    if (!tab) return;
    tab.received = true;
    tab.terminal.write(data);
  }

  /** True once the tab has rendered at least one byte of shell output. */
  hasOutput(id: string): boolean {
    return this.tabs.find((entry) => entry.id === id)?.received ?? false;
  }

  writeActive(data: string | Uint8Array): void {
    this.tabs[this.active]?.terminal.write(data);
  }

  clearActive(): void {
    this.tabs[this.active]?.terminal.clear();
  }

  fitActive(): void {
    try {
      this.tabs[this.active]?.fit.fit();
    } catch {
      // ignore: collapsed panel
    }
  }

  applyTheme(theme: TerminalTheme): void {
    for (const tab of this.tabs) {
      tab.terminal.options.theme = theme.theme;
      tab.terminal.options.fontFamily = theme.fontFamily;
      tab.terminal.options.fontSize = theme.fontSize;
      tab.terminal.options.cursorStyle = theme.cursorStyle;
    }
  }

  setFontSize(size: number): void {
    for (const tab of this.tabs) tab.terminal.options.fontSize = size;
    this.fitActive();
  }

  sessions(): string[] {
    return this.tabs.map((tab) => tab.id);
  }
}
