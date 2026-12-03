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

  it('does not retry a timed-out start while that start is still pending', async () => {
    let running = 0;
    let overlapped = false;
    const releases: (() => void)[] = [];
    const slow = defineExtension({
      ...base,
      id: 'slow',
      enabledByDefault: true,
      start: () => {
        running += 1;
        if (running > 1) overlapped = true;
        // The first start outlives the bound; later ones are quick.
        if (releases.length > 0) {
          running -= 1;
          return undefined;
        }
        return new Promise<void>((resolve) => {
          releases.push(() => {
            running -= 1;
            resolve();
          });
        });
      },
    });
    const { runtime } = setup([slow], { hookTimeoutMs: 20 });
    await runtime.startAll();
    expect(runtime.get('slow')?.status).toBe('failed');
    const retried = runtime.retry('slow');
    await new Promise((resolve) => setTimeout(resolve, 5));
    // Still waiting for the first start to settle: no second instance yet.
    expect(running).toBe(1);
    expect(overlapped).toBe(false);
    releases[0]?.();
    await retried;
    expect(overlapped).toBe(false);
    expect(runtime.get('slow')?.status).toBe('running');
  });

  it('does not wait forever for a start that never settles: Retry gives up after one more bound', async () => {
    vi.useFakeTimers();
    try {
      const start = vi.fn(() => new Promise<void>(() => undefined));
      const stuck = defineExtension({ ...base, id: 'stuck', enabledByDefault: true, start });
      const { runtime, onError } = setup([stuck], { hookTimeoutMs: 20 });
      const started = runtime.startAll();
      await vi.advanceTimersByTimeAsync(20);
      await started;
      expect(runtime.get('stuck')?.status).toBe('failed');

      let settled = false;
      const retried = runtime.retry('stuck').then(() => {
        settled = true;
      });
      await vi.advanceTimersByTimeAsync(19);
      expect(settled).toBe(false);
      await vi.advanceTimersByTimeAsync(2);
      await retried;
      // Nothing was started beside the pending hook; the card says why.
      expect(start).toHaveBeenCalledTimes(1);
      expect(runtime.get('stuck')?.status).toBe('failed');
      expect(String(runtime.get('stuck')?.error)).toMatch(/has not finished yet/);
      expect(onError).toHaveBeenCalledWith(expect.anything(), 'stuck', 'retry');
    } finally {
      vi.useRealTimers();
    }
  });

  it('starts no second instance beside a pending start when the plugin is switched off and on', async () => {
    let live = 0;
    let first = true;
    const p = defineExtension({
      ...base,
      id: 'p',
      enabledByDefault: true,
      start: () => {
        live += 1;
        if (!first) return undefined;
        first = false;
        return new Promise<void>(() => undefined);
      },
    });
    const { runtime } = setup([p], { hookTimeoutMs: 20 });
    await runtime.startAll();
    expect(runtime.get('p')?.status).toBe('failed');
    await runtime.setEnabled('p', false);
    await runtime.setEnabled('p', true);
    expect(live).toBe(1);
    expect(runtime.get('p')?.status).toBe('failed');
    expect(String(runtime.get('p')?.error)).toMatch(/has not finished yet/);
    // Retry after that still waits for the hung start (it was not forgotten).
    await runtime.retry('p');
    expect(live).toBe(1);
  });

  it('starts no second instance beside a pending stop when the plugin is switched back on', async () => {
    let live = 0;
    let release = (): void => undefined;
    const p = defineExtension({
      ...base,
      id: 'q',
      enabledByDefault: true,
      start: () => {
        live += 1;
      },
      stop: () =>
        new Promise<void>((resolve) => {
          release = resolve;
        }),
    });
    const { runtime } = setup([p], { hookTimeoutMs: 20 });
    await runtime.startAll();
    await runtime.setEnabled('q', false);
    expect(runtime.get('q')?.status).toBe('failed');
    await runtime.setEnabled('q', true);
    expect(live).toBe(1);
    // Once the stop settles, the plugin starts again.
    release();
    await tick();
    await runtime.retry('q');
    expect(live).toBe(2);
    expect(runtime.get('q')?.status).toBe('running');
  });

  it('ignores a runtime error reported after the plugin stopped', async () => {
    const p = defineExtension({ ...base, id: 'r', enabledByDefault: true, start: () => undefined });
    const { runtime } = setup([p]);
    await runtime.startAll();
    await runtime.stop('r');
    runtime.reportRuntimeError('r', new Error('late'), 'hover');
    expect(runtime.get('r')?.runtimeError).toBeUndefined();
  });

  it('does not start a plugin that was stopped while its start waited on a hung hook', async () => {
    let starts = 0;
    let release = (): void => undefined;
    const q = defineExtension({
      ...base,
      id: 'q',
      enabledByDefault: true,
      start: () => {
        starts += 1;
      },
      stop: () =>
        new Promise<void>((resolve) => {
          release = resolve;
        }),
    });
    const { runtime } = setup([q], { hookTimeoutMs: 200 });
    await runtime.startAll();
    await runtime.setEnabled('q', false);
    const enabling = runtime.setEnabled('q', true);
    await tick();
    const stopping = runtime.stopAll();
    release();
    await enabling;
    await stopping;
    expect(starts).toBe(1);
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
