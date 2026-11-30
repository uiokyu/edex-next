// The single data-access facade for the UI.
//
// Modules never import `bridge` directly: they call `api`, which is either the
// Tauri shell or the in-browser demo. That keeps every panel previewable with
// `npm run dev` and keeps the "is there a backend?" question in one file.

import { inTauri, invoke, send } from './bridge';
import {
  demoConnections,
  demoListing,
  demoSnapshot,
  demoText,
} from './demo';
import type {
  ConnEntry,
  CoreCommand,
  DirListing,
  Settings,
  Snapshot,
} from './protocol';

type TauriGlobal = {
  core?: {
    convertFileSrc?: (path: string) => string;
  };
};

export const api = {
  async snapshot(): Promise<Snapshot | null> {
    if (!inTauri) return demoSnapshot();
    try {
      return await invoke<Snapshot | null>('snapshot');
    } catch {
      return null;
    }
  },

  async settings(): Promise<Settings | undefined> {
    if (!inTauri) return undefined;
    try {
      return await invoke<Settings>('settings');
    } catch {
      return undefined;
    }
  },

  async saveSettings(): Promise<void> {
    if (inTauri) await invoke('save_settings');
  },

  async dispatch(command: CoreCommand): Promise<void> {
    if (inTauri) await send(command);
  },

  async fsList(path?: string): Promise<DirListing> {
    if (!inTauri) return demoListing(path);
    return invoke<DirListing>('fs_list', { path: path ?? null });
  },

  async fsRead(path: string): Promise<string> {
    if (!inTauri) return demoText(path);
    return invoke<string>('fs_read', { path, maxBytes: 128 * 1024 });
  },

  async openPath(path: string): Promise<void> {
    if (!inTauri) {
      console.info('[demo] open with system:', path);
      return;
    }
    await invoke('open_path', { path });
  },

  async connections(): Promise<ConnEntry[]> {
    if (!inTauri) return demoConnections();
    try {
      return await invoke<ConnEntry[]>('net_connections', { limit: 48 });
    } catch {
      return [];
    }
  },

  scaleTime(): number {
    return inTauri ? 1 : 1;
  },

  /** Asset protocol URL for a local file (media playback, PDF.js). */
  fileUrl(path: string): string {
    const tauri = (globalThis as { __TAURI__?: TauriGlobal }).__TAURI__;
    const convert = tauri?.core?.convertFileSrc;
    if (!convert) return path;
    try {
      return convert(path);
    } catch {
      return path;
    }
  },
};
