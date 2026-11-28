/**
 * When the connection fails, Snowdrop tries again by itself with a growing wait, says what happened
 * when the event stream gives up, and leaves what needs the user to them.
 */
import { describe, expect, it, vi } from 'vitest';
import { MockBackend } from '@/core/backend/mock';
import { AppError, ManualScheduler, type ErrorKind } from '@/core/lib';
import { MemoryMessageRepository } from '@/core/persistence';
import { createStores } from '@/core/stores';
import { SyncService } from './SyncService';

const NOW = Date.UTC(2026, 8, 30, 15, 30);
const flush = () => new Promise<void>((r) => setTimeout(r, 0));

function setup(random: () => number = () => 0) {
  const scheduler = new ManualScheduler(NOW);
  const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
  const real = backend.connect.bind(backend);
  let failWith: AppError | null = null;
  const connect = vi.spyOn(backend, 'connect').mockImplementation(() => {
    if (failWith) return Promise.reject(failWith);
    return real();
  });
  const stores = createStores();
  const sync = new SyncService({
    backend,
    repository: new MemoryMessageRepository(),
    stores,
    clock: scheduler,
    scheduler,
    onError: vi.fn(),
    random,
  });
  return {
    scheduler,
    backend,
    stores,
    sync,
    connect,
    fail: (kind: ErrorKind | null) => {
      failWith = kind ? new AppError(kind, 'down') : null;
    },
  };
}

/** Advances time, letting the work each timer starts finish. */
async function advance(scheduler: ManualScheduler, ms: number) {
  scheduler.advance(ms);
  await flush();
  await flush();
}

describe('reconnecting on its own', () => {
  it('retries a daemon that is not there at start-up after 2 s, then 4, 8, 16, 32 and every 60 s', async () => {
    const { scheduler, sync, connect, fail, stores } = setup();
    fail('unreachable');
    await sync.start().catch(() => undefined);
    expect(connect).toHaveBeenCalledTimes(1);
    expect(stores.session.getState().retrying).toBe(true);
    let calls = 1;
    for (const wait of [2_000, 4_000, 8_000, 16_000, 32_000, 60_000, 60_000]) {
      await advance(scheduler, wait - 1);
      expect(connect).toHaveBeenCalledTimes(calls);
      await advance(scheduler, 1);
      calls += 1;
      expect(connect).toHaveBeenCalledTimes(calls);
    }
    await sync.stop();
  });

  it('shortens each wait by up to 10% at random', async () => {
    const { scheduler, sync, connect, fail } = setup(() => 1);
    fail('timeout');
    await sync.start().catch(() => undefined);
    await advance(scheduler, 1_799);
    expect(connect).toHaveBeenCalledTimes(1);
    await advance(scheduler, 1);
    expect(connect).toHaveBeenCalledTimes(2);
    await sync.stop();
  });

  it('connects when it works again, and the next failure starts over at 2 s', async () => {
    const { scheduler, sync, connect, fail, stores, backend } = setup();
    fail('unreachable');
    await sync.start().catch(() => undefined);
    await advance(scheduler, 2_000);
    await advance(scheduler, 4_000);
    expect(connect).toHaveBeenCalledTimes(3);
    fail(null);
    await advance(scheduler, 8_000);
    expect(stores.session.getState()).toMatchObject({ link: 'online', phase: 'ready' });
    expect(stores.session.getState().retrying).toBe(false);
    // Nothing more is planned once it is up.
    await advance(scheduler, 120_000);
    expect(connect).toHaveBeenCalledTimes(4);
    // The stream gives up later: the wait is 2 s again, not 16.
    backend.emit('status', 'error');
    await advance(scheduler, 1_999);
    expect(connect).toHaveBeenCalledTimes(4);
    await advance(scheduler, 1);
    expect(connect).toHaveBeenCalledTimes(5);
    expect(stores.session.getState()).toMatchObject({ link: 'online' });
    await sync.stop();
  });

  it('a manual start tries at once and starts the waits over', async () => {
    const { scheduler, sync, connect, fail } = setup();
    fail('unreachable');
    await sync.start().catch(() => undefined);
    await advance(scheduler, 2_000);
    await advance(scheduler, 4_000);
    expect(connect).toHaveBeenCalledTimes(3);
    // The Retry button, with the next automatic try 8 s away.
    await sync.start().catch(() => undefined);
    expect(connect).toHaveBeenCalledTimes(4);
    await advance(scheduler, 1_999);
    expect(connect).toHaveBeenCalledTimes(4);
    await advance(scheduler, 1);
    expect(connect).toHaveBeenCalledTimes(5);
    await sync.stop();
  });

  it('stops trying when the service is stopped', async () => {
    const { scheduler, sync, connect, fail, stores } = setup();
    fail('unreachable');
    await sync.start().catch(() => undefined);
    await sync.stop();
    expect(stores.session.getState().retrying).toBe(false);
    await advance(scheduler, 300_000);
    expect(connect).toHaveBeenCalledTimes(1);
  });

  it.each([
    'no-account',
    'account-required',
    'not-installed',
    'storage-locked',
    'keyring-locked',
    'auth-failed',
    'config',
    'invalid-response',
    'account-unavailable',
  ] as const)(
    'does not hurry to retry %s: it needs the user or has its own retry',
    async (kind) => {
      const { scheduler, sync, connect, fail, stores } = setup();
      fail(kind);
      await sync.start().catch(() => undefined);
      expect(stores.session.getState().retrying).toBe(false);
      // Only account-unavailable is tried again, and only at its own 60 s.
      await advance(scheduler, 59_000);
      expect(connect).toHaveBeenCalledTimes(1);
      await sync.stop();
    },
  );

  it('says what happened when the event stream gives up, and tries again on its own', async () => {
    const { scheduler, sync, connect, stores, backend } = setup();
    await sync.start();
    expect(stores.session.getState().error).toBeNull();
    backend.emit('status', 'error');
    expect(stores.session.getState()).toMatchObject({ link: 'error', phase: 'degraded' });
    expect(stores.session.getState().error?.kind).toBe('connection-lost');
    expect(stores.session.getState().retrying).toBe(true);
    await advance(scheduler, 2_000);
    expect(connect).toHaveBeenCalledTimes(2);
    expect(stores.session.getState()).toMatchObject({ link: 'online', error: null });
    await sync.stop();
  });

  it('keeps the error a failed connect brought rather than replacing it', async () => {
    const { sync, stores, backend, fail } = setup();
    await sync.start();
    fail('no-account');
    backend.emit('status', 'error');
    await sync.start().catch(() => undefined);
    expect(stores.session.getState().error?.kind).toBe('no-account');
    expect(stores.session.getState().retrying).toBe(false);
    await sync.stop();
  });
});
