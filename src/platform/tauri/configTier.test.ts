import { describe, expect, it } from 'vitest';
import { decodeConfigSnapshot, EVENT_CONFIG_CHANGED, tauriConfigTier } from './configTier';
import type { TauriIpc } from './ipc';

const entry = { text: '{}', raw: '{}', error: null };
const snapshot = {
  config: entry,
  css: { text: null, raw: null, error: null },
  themes: { 'a.json': entry },
};

function fakeIpc(reply: unknown) {
  const calls: { command: string; args: Record<string, unknown> | undefined }[] = [];
  const handlers = new Map<string, (payload: never) => void>();
  const ipc: TauriIpc = {
    invoke: <T>(command: string, args?: Record<string, unknown>) => {
      calls.push({ command, args });
      return Promise.resolve(reply as T);
    },
    listen: (event, handler) => {
      handlers.set(event, handler);
      return Promise.resolve(() => {
        handlers.delete(event);
      });
    },
  };
  return { ipc, calls, handlers };
}

describe('the Tauri config tier', () => {
  it('reads and decodes a snapshot', async () => {
    const { ipc, calls } = fakeIpc(snapshot);
    const got = await tauriConfigTier(ipc).read();
    expect(calls[0]?.command).toBe('config_tier_read');
    expect(got.config.text).toBe('{}');
    expect(got.themes['a.json']?.raw).toBe('{}');
  });

  it('refuses a reply that is not a snapshot', async () => {
    const { ipc } = fakeIpc({ config: 3 });
    await expect(tauriConfigTier(ipc).read()).rejects.toThrow(/config_tier_read/u);
  });

  it('survives hostile theme file names under a frozen prototype', () => {
    const got = decodeConfigSnapshot('x', {
      ...snapshot,
      themes: { constructor: entry, __proto__: entry },
    });
    expect(Object.keys(got.themes)).toContain('constructor');
  });

  it('sends a write with the base it was given', async () => {
    const { ipc, calls } = fakeIpc({ status: 'written' });
    const out = await tauriConfigTier(ipc).write('config.json', '{"a":1}', null);
    expect(out).toEqual({ status: 'written' });
    expect(calls[0]).toEqual({
      command: 'config_tier_write',
      args: { rel: 'config.json', text: '{"a":1}', base: null },
    });
  });

  it('decodes a conflict', async () => {
    const { ipc } = fakeIpc({ status: 'conflict', current: entry });
    const out = await tauriConfigTier(ipc).remove('themes/a.json', '{}');
    expect(out).toEqual({ status: 'conflict', current: entry });
  });

  it('rejects an unknown outcome', async () => {
    const { ipc } = fakeIpc({ status: 'maybe' });
    await expect(tauriConfigTier(ipc).write('config.json', '{}', null)).rejects.toThrow();
  });

  it('delivers change events, and drops one that does not decode', async () => {
    const { ipc, handlers } = fakeIpc(null);
    const seen: unknown[] = [];
    const off = await tauriConfigTier(ipc).onChange((s) => seen.push(s));
    const handler = handlers.get(EVENT_CONFIG_CHANGED);
    handler?.(snapshot as never);
    handler?.('garbage' as never);
    expect(seen).toHaveLength(1);
    off();
    expect(handlers.has(EVENT_CONFIG_CHANGED)).toBe(false);
  });
});
