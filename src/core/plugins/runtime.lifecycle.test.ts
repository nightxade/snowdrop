import { describe, expect, it, vi } from 'vitest';
import { createStores } from '@/core/stores';
import { Registries } from './registries';
import { PluginRuntime } from './runtime';
import { defineExtension, type PluginDefinition, type PluginHost } from './types';

function setup(plugins: PluginDefinition[], options: { hookTimeoutMs?: number } = {}) {
  const stores = createStores();
  const onError = vi.fn();
  const host: PluginHost = {
    stores,
    toast: vi.fn(),
    onError,
    backend: {
      kind: 'mock',
      status: () => 'online',
      sendText: vi.fn(() => Promise.resolve()),
      onMessage: () => () => undefined,
    },
  };
  const runtime = new PluginRuntime(host, new Registries(() => undefined), plugins, options);
  return { runtime, stores, onError };
}

const tick = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0));
const base = { name: 'P', description: '', authors: [] };

/** Fails the test (instead of hanging it) when `promise` doesn't settle in time. */
async function settlesWithin(promise: Promise<unknown>, ms: number): Promise<boolean> {
  return Promise.race([
    promise.then(
      () => true,
      () => true,
    ),
    new Promise<boolean>((resolve) =>
      setTimeout(() => {
        resolve(false);
      }, ms),
    ),
  ]);
}

describe('plugin runtime lifecycle', () => {
  it('stopAll during startAll leaves no settings subscription behind', async () => {
    let open = (): void => undefined;
    const slow = defineExtension({
      ...base,
      id: 'slow',
      enabledByDefault: true,
      start: () =>
        new Promise<void>((resolve) => {
          open = resolve;
        }),
    });
    const other = defineExtension({ ...base, id: 'other', start: () => undefined });
    const { runtime, stores } = setup([slow, other]);
    const boot = runtime.startAll();
    await tick();
    const stopping = runtime.stopAll();
    open();
    await boot;
    await stopping;
    stores.settings.getState().setPluginEnabled('other', true);
    await tick();
    expect(runtime.get('other')?.status).not.toBe('running');
  });

  it('a disable queued during retry wins', async () => {
    let fail = true;
    const p = defineExtension({
      ...base,
      id: 'p',
      enabledByDefault: true,
      start: () => {
        if (fail) throw new Error('boom');
      },
    });
    const { runtime, stores } = setup([p]);
    await runtime.startAll();
    fail = false;
    await runtime.retry('p');
    runtime.reportRuntimeError('p', new Error('boom'), 'hover');
    const retrying = runtime.retry('p');
    stores.settings.getState().setPluginEnabled('p', false);
    await retrying;
    await tick();
    const info = runtime.get('p');
    expect(info?.enabled).toBe(false);
    expect(info?.status).not.toBe('running');
  });

  it('a start that never settles is failed after the bound and does not block stopAll', async () => {
    const dispose = vi.fn();
    const hung = defineExtension({
      ...base,
      id: 'hung',
      enabledByDefault: true,
      start: (ctx) => {
        ctx.onDispose(dispose);
        return new Promise<void>(() => undefined);
      },
    });
    const { runtime } = setup([hung], { hookTimeoutMs: 20 });
    expect(await settlesWithin(runtime.startAll(), 500)).toBe(true);
    expect(runtime.get('hung')?.status).toBe('failed');
    expect(String(runtime.get('hung')?.error)).toMatch(/in time/);
    expect(dispose).toHaveBeenCalledTimes(1);
    expect(await settlesWithin(runtime.stopAll(), 500)).toBe(true);
  });

  it('a stop that never settles is failed after the bound, torn down, and can be disabled', async () => {
    const dispose = vi.fn();
    const hung = defineExtension({
      ...base,
      id: 'hung',
      enabledByDefault: true,
      start: (ctx) => {
        ctx.onDispose(dispose);
      },
      stop: () => new Promise<void>(() => undefined),
    });
    const { runtime } = setup([hung], { hookTimeoutMs: 20 });
    await runtime.startAll();
    expect(await settlesWithin(runtime.stopAll(), 500)).toBe(true);
    expect(runtime.get('hung')?.status).toBe('failed');
    expect(String(runtime.get('hung')?.error)).toMatch(/in time/);
    expect(dispose).toHaveBeenCalledTimes(1);
    await runtime.setEnabled('hung', false);
    expect(runtime.get('hung')?.status).toBe('stopped');
  });

  it('ignores a runtime error reported after the plugin stopped', async () => {
    const p = defineExtension({ ...base, id: 'r', enabledByDefault: true, start: () => undefined });
    const { runtime } = setup([p]);
    await runtime.startAll();
    await runtime.stop('r');
    runtime.reportRuntimeError('r', new Error('late'), 'hover');
    expect(runtime.get('r')?.runtimeError).toBeUndefined();
  });

  it('never starts a plugin once stopAll has run', async () => {
    const start = vi.fn();
    const p = defineExtension({ ...base, id: 'p', start });
    const { runtime } = setup([p]);
    await runtime.stopAll();
    await runtime.startAll();
    await runtime.setEnabled('p', true);
    expect(start).not.toHaveBeenCalled();
  });
});
