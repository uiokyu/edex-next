// The single data-access facade for the UI.
//
// Modules never import `bridge` directly: they call `api`, which is either the
// Tauri shell or the in-browser demo. That keeps every panel previewable with
// `npm run dev` and keeps the "is there a backend?" question in one file.

import { hasBackend, httpMode, invoke, send } from './bridge';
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
  LatencyReport,
  NetLocation,
  NetworkInfo,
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
    if (!hasBackend) return demoSnapshot();
    try {
      return await invoke<Snapshot | null>('snapshot');
    } catch {
      return null;
    }
  },

  async settings(): Promise<Settings | undefined> {
    if (!hasBackend) return undefined;
    try {
      return await invoke<Settings>('settings');
    } catch {
      return undefined;
    }
  },

  async saveSettings(): Promise<void> {
    if (hasBackend) await invoke('save_settings');
  },

  async dispatch(command: CoreCommand): Promise<void> {
    if (hasBackend) await send(command);
  },

  async fsList(path?: string): Promise<DirListing> {
    if (!hasBackend) return demoListing(path);
    return invoke<DirListing>('fs_list', { path: path ?? null });
  },

  async fsRead(path: string): Promise<string> {
    if (!hasBackend) return demoText(path);
    return invoke<string>('fs_read', { path, maxBytes: 128 * 1024 });
  },

  async openPath(path: string): Promise<void> {
    if (!hasBackend) {
      console.info('[demo] open with system:', path);
      return;
    }
    await invoke('open_path', { path });
  },

  async connections(): Promise<ConnEntry[]> {
    if (!hasBackend) return demoConnections();
    try {
      return await invoke<ConnEntry[]>('net_connections', { limit: 48 });
    } catch {
      return [];
    }
  },

  async probeLatency(): Promise<LatencyReport[]> {
    if (!hasBackend) {
      return [
        { target: 'cloudflare', ms: 12 + Math.round(Math.random() * 6) },
        { target: 'google', ms: 18 + Math.round(Math.random() * 8) },
        { target: 'quad9', ms: 22 + Math.round(Math.random() * 10) },
      ];
    }
    try {
      return await invoke<LatencyReport[]>('net_probe');
    } catch {
      return [];
    }
  },

  async location(): Promise<NetLocation | null> {
    if (!hasBackend) {
      return {
        ip: '203.0.113.42',
        city: 'Shanghai',
        region: 'Shanghai',
        country: 'China',
        isp: 'Demo Network',
        lat: 31.22,
        lon: 121.46,
      };
    }
    try {
      return await invoke<NetLocation | null>('net_location');
    } catch {
      return null;
    }
  },

  async netInfo(): Promise<NetworkInfo | null> {
    if (!hasBackend) return { gateway: '192.168.1.1', dns: ['1.1.1.1', '8.8.8.8'] };
    try {
      return await invoke<NetworkInfo>('net_info');
    } catch {
      return null;
    }
  },

  async ptyReplay(session: string): Promise<string | null> {
    if (!hasBackend) return null;
    try {
      return await invoke<string>('pty_replay', { session });
    } catch {
      return null;
    }
  },

  async setSettings(settings: Settings): Promise<Settings> {
    if (!hasBackend) return settings;
    return invoke<Settings>('set_settings', { settings });
  },

  /** URL the browser can load a local file from (media player, PDF.js). */
  fileUrl(path: string): string {
    const tauri = (globalThis as { __TAURI__?: TauriGlobal }).__TAURI__;
    const convert = tauri?.core?.convertFileSrc;
    if (convert) {
      try {
        return convert(path);
      } catch {
        return path;
      }
    }
    // `edex-serve` streams files through /file because an http page cannot read
    // file:// URLs.
    if (httpMode) return `/file?path=${encodeURIComponent(path)}`;
    return path;
  },
};
