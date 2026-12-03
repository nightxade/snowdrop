import { describe, expect, it, vi } from 'vitest';
import { MockBackend } from '@/core/backend/mock';
import { messageId, type Message } from '@/core/domain';
import { ManualScheduler } from '@/core/lib';
import { MemoryMessageRepository } from '@/core/persistence';
import { createStores } from '@/core/stores';
import { ExpiryService, type ExpiryHost, type ExpiryServiceDeps } from './ExpiryService';
import type { DeletedMessages } from './deletedMessages';

const NOW = Date.UTC(2026, 8, 30, 15, 30);

function setup(
  connected: boolean,
  purgeIntervalMs = 1_000,
  extra: Partial<ExpiryServiceDeps> = {},
) {
  const scheduler = new ManualScheduler(NOW);
  const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
  const repository = new MemoryMessageRepository();
  const stores = createStores();
  const expiry = new ExpiryService({
    backend,
    repository,
    stores,
    clock: scheduler,
    scheduler,
    purgeIntervalMs,
    ...extra,
  });
  let running: Promise<void> = Promise.resolve();
  const queued: string[] = [];
  const announced: string[] = [];
  const host: ExpiryHost = {
    isConnected: () => connected,
    generation: () => 0,
    runQueued: (name, task) => {
      queued.push(name);
      running = task();
    },
    announceRemoved: (m) => announced.push(m.id),
  };
  expiry.attach(host);
  const conv = backend.world.conversationIds.get('crux')!;
  const authorId = backend.world.self.id;
  const message = (sentAt: number, expiresAt: number): Message => ({
    id: messageId(authorId, sentAt),
    conversationId: conv,
    authorId,
    sentAt,
    receivedAt: NOW,
    body: 'hi',
    ranges: [],
    attachments: [],
    reactions: [],
    status: 'sent',
    kind: 'normal',
    expiresAt,
  });
  return { settle: () => running, scheduler, repository, expiry, queued, announced, message };
}

describe('ExpiryService', () => {
  it('purges an expired message on its schedule, tombstones it and announces it', async () => {
    const { scheduler, repository, expiry, queued, announced, message, settle } = setup(true);
    const m = message(NOW, NOW + 5_000);
    await repository.upsert(m, (a) => a);
    expiry.noteExpiry(m.expiresAt!);
    scheduler.advance(5_000);
    await settle();
    expect(queued).toEqual(['purge']);
    expect(await repository.get(m.id)).toBeUndefined();
    expect(expiry.hasPurged(m.id)).toBe(true);
    expect(announced).toEqual([m.id]);
    expiry.teardown();
  });

  it('purges a message with a timer longer than the beat at its time, not at a later beat', async () => {
    const { scheduler, repository, expiry, announced, message, settle } = setup(true, 30_000);
    const first = message(NOW, NOW + 35_000);
    const second = message(NOW + 1, NOW + 95_000);
    await repository.upsert(first, (a) => a);
    await repository.upsert(second, (a) => a);
    expiry.schedulePurge(0);
    scheduler.advance(0);
    await settle();
    expiry.noteExpiry(first.expiresAt!);
    expiry.noteExpiry(second.expiresAt!);
    scheduler.advance(34_000);
    await settle();
    expect(announced).toEqual([]);
    scheduler.advance(1_000);
    await settle();
    expect(announced).toEqual([first.id]);
    scheduler.advance(59_000);
    await settle();
    expect(announced).toEqual([first.id]);
    scheduler.advance(1_000);
    await settle();
    expect(announced).toEqual([first.id, second.id]);
    expiry.teardown();
  });

  it('arms the next expiry found in the repository after a purge', async () => {
    const { scheduler, repository, expiry, announced, message, settle } = setup(true, 30_000);
    const soon = message(NOW, NOW + 1_000);
    const later = message(NOW + 1, NOW + 50_000);
    await repository.upsert(soon, (a) => a);
    await repository.upsert(later, (a) => a);
    scheduler.advance(1_000);
    await expiry.purgeExpired();
    expect(announced).toEqual([soon.id]);
    scheduler.advance(48_999);
    await settle();
    expect(announced).toEqual([soon.id]);
    scheduler.advance(1);
    await settle();
    expect(announced).toEqual([soon.id, later.id]);
    expiry.teardown();
  });

  it('schedules nothing while the engine is not connected', async () => {
    const { scheduler, repository, expiry, queued, message } = setup(false);
    await repository.upsert(message(NOW, NOW + 1_000), (a) => a);
    expiry.schedulePurge(1_000);
    scheduler.advance(60_000);
    expect(queued).toEqual([]);
  });

  it('stops purging after teardown', () => {
    const { scheduler, expiry, queued } = setup(true);
    expiry.schedulePurge(1_000);
    expiry.teardown();
    scheduler.advance(60_000);
    expect(queued).toEqual([]);
  });

  it('keeps the tombstone set bounded, evicting the oldest', () => {
    const { expiry } = setup(true);
    const ids = Array.from({ length: 2_001 }, (_, i) => messageId('a', i));
    for (const id of ids) expiry.rememberPurged(id);
    expect(expiry.hasPurged(ids[0]!)).toBe(false);
    expect(expiry.hasPurged(ids[2_000]!)).toBe(true);
  });

  it('does not re-arm a timer when stopped during a purge', async () => {
    const { scheduler, repository, expiry, message } = setup(true);
    await repository.upsert(message(NOW, NOW + 1_000), (a) => a);
    await repository.upsert(message(NOW + 1, NOW + 3_600_000), (a) => a);
    scheduler.advance(2_000);
    const nextExpiry = repository.nextExpiry.bind(repository);
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    vi.spyOn(repository, 'nextExpiry').mockImplementation(async () => {
      await gate;
      return nextExpiry();
    });
    const purging = expiry.purgeExpired();
    await new Promise<void>((r) => setTimeout(r, 0));
    expiry.teardown();
    release();
    await purging;
    expect(scheduler.pending).toBe(0);
  });

  it('purges nothing once stopped, whatever was in flight', async () => {
    const { scheduler, repository, expiry, announced, message } = setup(true);
    const m = message(NOW, NOW + 1_000);
    await repository.upsert(m, (a) => a);
    scheduler.advance(2_000);
    const expired = repository.expired.bind(repository);
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    vi.spyOn(repository, 'expired').mockImplementation(async (...args) => {
      const found = await expired(...args);
      await gate;
      return found;
    });
    const purging = expiry.purgeExpired();
    await new Promise<void>((r) => setTimeout(r, 0));
    expiry.teardown();
    release();
    expect(await purging).toBe(0);
    expect(await repository.get(m.id)).toBeDefined();
    expect(announced).toEqual([]);
    expect(scheduler.pending).toBe(0);
  });

  it('tombstones the messages purged before one whose delete fails, and skips that one this beat', async () => {
    const added: string[][] = [];
    const deleted = {
      addExpired: (ids: string[]) => added.push(ids),
    } as unknown as DeletedMessages;
    const onError = vi.fn();
    const { repository, expiry, announced, message } = setup(true, 1_000, { deleted, onError });
    const a = message(NOW - 3, NOW - 1);
    const b = message(NOW - 2, NOW - 1);
    const c = message(NOW - 1, NOW - 1);
    await repository.upsertMany([a, b, c], { backfill: false, merge: (x) => x });
    const del = repository.delete.bind(repository);
    vi.spyOn(repository, 'delete').mockImplementation(async (id) => {
      if (id === b.id) throw new Error('disk');
      await del(id);
    });
    await expect(expiry.purgeExpired()).resolves.toBe(2);
    expect(announced).toEqual([a.id, c.id]);
    expect(added).toEqual([[a.id, c.id]]);
    expect(await repository.get(b.id)).toBeDefined();
    expect(onError).toHaveBeenCalledTimes(1);
    expiry.teardown();
  });

  it('purges every due message on a beat, in batches', async () => {
    const { scheduler, repository, expiry, message, settle } = setup(true, 30_000);
    const all = Array.from({ length: 1_200 }, (_, i) => message(i + 1, NOW - 1));
    await repository.upsertMany(all, { backfill: false, merge: (x) => x });
    expiry.schedulePurge(0);
    scheduler.advance(0);
    const done = settle();
    for (let i = 0; i < 6; i++) {
      await new Promise<void>((r) => setTimeout(r, 0));
      scheduler.advance(0);
    }
    await done;
    expect(await repository.expired(NOW, 5_000)).toEqual([]);
    expiry.teardown();
  });
});
