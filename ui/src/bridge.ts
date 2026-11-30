// The only module that knows whether a Tauri host is present.
//
// Everything else talks to `invoke`/`onEvent` and stays testable in a plain
// browser (the UI runs with mock data in `npm run dev`, which is what makes
// CSS iteration fast without rebuilding Rust).

import type { CoreCommand, CoreEvent } from './protocol';

type TauriGlobal = {
  core: { invoke: <T>(cmd: string, args?: Record<string, unknown>) => Promise<T> };
  event: {
    listen: <T>(
      name: string,
      handler: (event: { payload: T }) => void,
    ) => Promise<() => void>;
  };
};

const tauri = (globalThis as { __TAURI__?: TauriGlobal }).__TAURI__;

/** True when running inside the real desktop shell. */
export const inTauri = Boolean(tauri?.core);

export async function invoke<T>(
  command: string,
  args: Record<string, unknown> = {},
): Promise<T> {
  if (!tauri) {
    throw new Error(`invoke("${command}") called outside the desktop shell`);
  }
  return tauri.core.invoke<T>(command, args);
}

/** Sends one core command through the single `dispatch` handler. */
export async function send(command: CoreCommand): Promise<void> {
  await invoke<void>('dispatch', { command });
}

/** Subscribes to `edex://event`; resolves to an unsubscribe function. */
export async function onCoreEvent(
  handler: (event: CoreEvent) => void,
): Promise<() => void> {
  if (!tauri) return () => {};
  return tauri.event.listen<CoreEvent>('edex://event', (event) =>
    handler(event.payload),
  );
}
