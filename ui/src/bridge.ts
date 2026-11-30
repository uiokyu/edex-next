// The only module that knows how the UI reaches the core.
//
// Three transports, one interface:
//   * Tauri        — `invoke` + `edex://event` (desktop shell)
//   * WebSocket    — `ws://<host>/ws`, JSON-RPC + pushed events (`edex-serve`)
//   * none         — static build with demo data (`npm run dev` / file://)
//
// Everything else calls `invoke`/`onCoreEvent` and does not care which is live.

import type { CoreCommand, CoreEvent } from './protocol';

type TauriGlobal = {
  core: { invoke: <T>(cmd: string, args?: Record<string, unknown>) => Promise<T> };
  event: {
    listen: <T>(name: string, handler: (event: { payload: T }) => void) => Promise<() => void>;
  };
};

const tauri = (globalThis as { __TAURI__?: TauriGlobal }).__TAURI__;
const overHttp = typeof location !== 'undefined' && /^https?:$/.test(location.protocol);

/** Running inside the desktop shell. */
export const inTauri = Boolean(tauri?.core);
/** Running against a real core, either transport. */
export const hasBackend = inTauri || overHttp;
/** Served over http(s) by edex-serve, so the core lives behind a websocket. */
export const httpMode = overHttp;

// ------------------------------------------------------------ websocket RPC

type Pending = {
  resolve: (value: unknown) => void;
  reject: (error: Error) => void;
};

const pending = new Map<number, Pending>();
const listeners = new Set<(event: CoreEvent) => void>();
let socket: WebSocket | null = null;
let connecting: Promise<void> | null = null;
let nextId = 1;

function connect(): Promise<void> {
  if (inTauri) return Promise.resolve();
  if (!overHttp) return Promise.reject(new Error('no backend transport available'));
  if (connecting) return connecting;

  connecting = new Promise<void>((resolve, reject) => {
    const ws = new WebSocket(`ws://${location.host}/ws`);
    socket = ws;

    ws.addEventListener('open', () => resolve());
    ws.addEventListener('error', () => reject(new Error('websocket connection failed')));
    ws.addEventListener('close', () => {
      socket = null;
      connecting = null;
    });
    ws.addEventListener('message', (event) => {
      let message: Record<string, unknown>;
      try {
        message = JSON.parse(String(event.data)) as Record<string, unknown>;
      } catch {
        return;
      }
      if (typeof message.id === 'number' && 'ok' in message) {
        const waiting = pending.get(message.id);
        pending.delete(message.id);
        if (!waiting) return;
        if (message.ok) waiting.resolve(message.result);
        else waiting.reject(new Error(String(message.error ?? 'rpc failed')));
        return;
      }
      if (typeof message.type === 'string') {
        for (const listener of listeners) listener(message as unknown as CoreEvent);
      }
    });
  });

  return connecting;
}

async function rpc<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  await connect();
  const id = nextId++;
  return new Promise<T>((resolve, reject) => {
    pending.set(id, { resolve: resolve as (value: unknown) => void, reject });
    socket?.send(JSON.stringify({ id, method, params }));
  });
}

// ------------------------------------------------------------------- public

export async function invoke<T>(
  command: string,
  args: Record<string, unknown> = {},
): Promise<T> {
  if (tauri?.core) return tauri.core.invoke<T>(command, args);
  if (!overHttp) throw new Error(`invoke("${command}") called without a backend`);

  switch (command) {
    case 'dispatch': {
      const core = args.command as CoreCommand;
      const { cmd, ...params } = core as CoreCommand & { cmd: string };
      return rpc<T>(cmd, params as Record<string, unknown>);
    }
    case 'snapshot':
      return rpc<T>('snapshot');
    case 'settings':
      return rpc<T>('settings');
    case 'save_settings':
      return rpc<T>('save_settings');
    case 'core_info':
      return rpc<T>('core_info');
    case 'home_dir':
      return rpc<T>('home_dir');
    case 'net_connections':
      return rpc<T>('net_connections', { limit: args.limit ?? null });
    case 'net_probe':
      return rpc<T>('net_probe');
    case 'net_location':
      return rpc<T>('net_location');
    case 'net_info':
      return rpc<T>('net_info');
    case 'pty_replay':
      return rpc<T>('pty_replay', { session: args.session });
    case 'set_settings':
      return rpc<T>('set_settings', { settings: args.settings });
    case 'fs_list':
      return rpc<T>('fs_list', { path: args.path ?? null });
    case 'fs_read':
      return rpc<T>('fs_read', { path: args.path, max_bytes: args.maxBytes ?? null });
    case 'open_path':
      return rpc<T>('open_path', { path: args.path });
    default:
      throw new Error(`unsupported command "${command}"`);
  }
}

/** Sends one core command through `dispatch`. */
export async function send(command: CoreCommand): Promise<void> {
  await invoke<void>('dispatch', { command });
}

/** Subscribes to core events; resolves to an unsubscribe function. */
export async function onCoreEvent(
  handler: (event: CoreEvent) => void,
): Promise<() => void> {
  if (tauri?.core) {
    return tauri.event.listen<CoreEvent>('edex://event', (event) => handler(event.payload));
  }
  if (overHttp) {
    await connect();
    listeners.add(handler);
    return () => listeners.delete(handler);
  }
  return () => {};
}
