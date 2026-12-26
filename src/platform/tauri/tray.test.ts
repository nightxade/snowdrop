import { describe, expect, it, vi } from 'vitest';
import type { TauriIpc } from './ipc';
import { EVENT_MARK_ALL_READ, onMarkAllRead } from './tray';
import trayRust from '../../../src-tauri/src/tray.rs?raw';

describe('onMarkAllRead', () => {
  it('calls the handler for the event the Rust side emits, until it is stopped', async () => {
    const handlers = new Map<string, (payload: never) => void>();
    const ipc = {
      invoke: vi.fn(),
      listen: (event: string, handler: (payload: never) => void) => {
        handlers.set(event, handler);
        return Promise.resolve(() => handlers.delete(event));
      },
    } as unknown as TauriIpc;
    const seen = vi.fn();
    const stop = await onMarkAllRead(seen, ipc);
    handlers.get(EVENT_MARK_ALL_READ)?.(null as never);
    expect(seen).toHaveBeenCalledExactlyOnceWith();
    stop();
    expect(handlers.size).toBe(0);
    expect(trayRust.includes(`"${EVENT_MARK_ALL_READ}"`)).toBe(true);
  });
});
