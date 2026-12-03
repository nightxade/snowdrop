import { describe, expect, it, vi } from 'vitest';
import { MockBackend } from '@/core/backend/mock';
import type { ChatBackend, HistoryPage, HistoryQuery } from '@/core/backend';
import { FeatureStore } from '@/core/backend/features';
import {
  directConversationId,
  mergeDuplicate,
  messageId,
  type ConversationId,
  type Message,
} from '@/core/domain';
import { ManualScheduler, systemScheduler, type Clock } from '@/core/lib';
import {
  createMemoryStorage,
  hydrateKeyValue,
  MemoryMessageRepository,
  webCryptoCipher,
  type KeyValueStorage,
} from '@/core/persistence';
import { createStores, type Stores } from '@/core/stores';
import { DeleteSyncService } from './DeleteSyncService';
import {
  DELETED_MESSAGES_KEY_PREFIX,
  DeletedMessages,
  MAX_CHAT_TOMBSTONES,
  MAX_DELETED_MESSAGES,
  MAX_EXPIRED_MESSAGES,
} from './deletedMessages';
import { ExpiryService } from './ExpiryService';
import { HistoryImportService } from './historyImport';
import { HistoryService } from './HistoryService';
import { ReceiptBuffer } from './ReceiptBuffer';
import { SendService } from './SendService';
import { SyncService } from './SyncService';

const NOW = Date.UTC(2026, 8, 30, 15, 30);
const SCOPE = 'signal-cli:+15551234567';
const CONV = directConversationId('alice');
const clock: Clock = { now: () => NOW };

/** A conversation's archive: oldest to newest, sent at 1..count, each with a stable cursor. */
function archive(count: number, conversationId: ConversationId = CONV): Message[] {
  return Array.from({ length: count }, (_, i) => ({
    id: messageId('alice', i + 1),
    conversationId,
    authorId: 'alice',
    sentAt: i + 1,
    receivedAt: i + 1,
    body: `message ${i + 1}`,
    ranges: [],
    attachments: [],
    reactions: [],
    status: 'read' as const,
    kind: 'normal' as const,
    historyCursor: `archive-1:${i + 1}`,
  }));
}

/** The archive as the real adapter serves it: newest page first, older pages by cursor. */
class FakeArchive {
  readonly capabilities = new FeatureStore(['history', 'historyArchive']);
  fetches = 0;

  constructor(private readonly all: Message[]) {}

  getHistoryArchiveId(): Promise<string | null> {
    return Promise.resolve('archive-1');
  }

  fetchHistory(_conversationId: ConversationId, query: HistoryQuery): Promise<HistoryPage> {
    this.fetches += 1;
    let endExclusive = this.all.length;
    if (query.beforeCursor !== undefined) {
      const index = this.all.findIndex((m) => m.historyCursor === query.beforeCursor);
      endExclusive = index === -1 ? 0 : index;
    }
    const start = Math.max(0, endExclusive - query.limit);
    return Promise.resolve({
      messages: this.all.slice(start, endExclusive),
      hasMoreBefore: start > 0,
    });
  }
}

function storageAndDeleted(storage: KeyValueStorage = createMemoryStorage()) {
  return { storage, deleted: new DeletedMessages(storage, () => SCOPE) };
}

function history(
  repository: MemoryMessageRepository,
  stores: Stores,
  fake: FakeArchive,
  deleted: DeletedMessages,
): HistoryService {
  return new HistoryService({
    backend: fake as unknown as ChatBackend,
    repository,
    stores,
    clock,
    pageSize: 3,
    deleted,
  });
}

async function seedLocal(repository: MemoryMessageRepository, messages: Message[]): Promise<void> {
  await repository.upsertMany(messages, { backfill: false, merge: mergeDuplicate });
}

function windowSentAts(stores: Stores): number[] {
  const w = stores.messages.getState().windows[CONV];
  return (w?.ids ?? []).map((id) => w!.byId[id]!.sentAt);
}

function sender(repository: MemoryMessageRepository, stores: Stores, deleted: DeletedMessages) {
  const scheduler = new ManualScheduler(NOW);
  const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
  backend.capabilities.setFeature('deleteSync', false);
  return new SendService({ backend, repository, stores, clock: scheduler, deleted });
}

function importer(
  repository: MemoryMessageRepository,
  stores: Stores,
  storage: KeyValueStorage,
  fake: FakeArchive,
  deleted: DeletedMessages,
): HistoryImportService {
  stores.session.getState().markSynced();
  stores.conversations.getState().upsertMany([
    {
      id: CONV,
      kind: 'direct',
      title: 'alice',
      memberIds: [],
      adminIds: [],
      expireTimerSec: 0,
      lastActivityAt: 0,
    },
  ]);
  return new HistoryImportService({
    backend: fake,
    repository,
    stores,
    storage,
    scope: () => SCOPE,
    clock,
    scheduler: systemScheduler,
    yieldMs: 0,
    pageSize: 2,
    deleted,
  });
}

function deleteSync(repository: MemoryMessageRepository, stores: Stores, deleted: DeletedMessages) {
  return new DeleteSyncService({
    repository,
    stores,
    announceRemoved: () => undefined,
    rememberPurged: () => undefined,
    deleted,
  });
}

const sentAts = async (repository: MemoryMessageRepository): Promise<number[]> =>
  (await repository.page(CONV, { limit: 500 })).map((m) => m.sentAt).sort((a, b) => a - b);

describe('DeletedMessages', () => {
  it('remembers single messages and chat marks, across a restart', () => {
    const { storage, deleted } = storageAndDeleted();
    deleted.addMessages([messageId('alice', 4)]);
    deleted.clearUpTo(CONV, 2);
    const again = new DeletedMessages(storage, () => SCOPE);
    expect(again.keep(archive(6)).map((x) => x.sentAt)).toEqual([3, 5, 6]);
    expect(again.clearedUpTo(CONV)).toBe(2);
  });

  it('is empty again once its record is erased (sign-out, erase all data)', () => {
    const { storage, deleted } = storageAndDeleted();
    deleted.addMessages([messageId('alice', 4)]);
    deleted.clearUpTo(CONV, 2);
    expect(deleted.keep(archive(6))).toHaveLength(3);
    const key = `${DELETED_MESSAGES_KEY_PREFIX}:${SCOPE}`;
    expect(storage.keys?.()).toContain(key);
    storage.removeItem(key);
    expect(deleted.keep(archive(6))).toHaveLength(6);
    expect(deleted.clearedUpTo(CONV)).toBeUndefined();
  });

  it('checks a live message by id only, never against the cleared mark', () => {
    const { deleted } = storageAndDeleted();
    deleted.addMessages([messageId('alice', 4)]);
    deleted.addExpired([messageId('alice', 7)]);
    deleted.clearUpTo(CONV, 100);
    expect(deleted.isTombstoned(messageId('alice', 4))).toBe(true);
    expect(deleted.isTombstoned(messageId('alice', 7))).toBe(true);
    expect(deleted.isTombstoned(messageId('alice', 50))).toBe(false);
  });

  it('keeps one mark per conversation (the newest) and ignores nonsense', () => {
    const { deleted } = storageAndDeleted();
    deleted.clearUpTo(CONV, 5);
    deleted.clearUpTo(CONV, 3);
    deleted.clearUpTo(CONV, Number.NaN);
    expect(deleted.clearedUpTo(CONV)).toBe(5);
  });

  it('never lets a mark be later than when it was written', () => {
    const { deleted } = storageAndDeleted();
    const FAR = Date.UTC(2100, 0, 1);
    deleted.clearUpTo(CONV, FAR, 1_000);
    expect(deleted.clearedUpTo(CONV)).toBe(1_000);
    const later = new DeletedMessages(
      createMemoryStorage(),
      () => SCOPE,
      () => 500,
    );
    later.clearUpTo(CONV, FAR);
    expect(later.clearedUpTo(CONV)).toBe(500);
  });

  it('clamps a stored mark on load: to its write time, or to now for an old record', () => {
    const storage = createMemoryStorage();
    const key = `${DELETED_MESSAGES_KEY_PREFIX}:${SCOPE}`;
    const FAR = Date.UTC(2100, 0, 1);
    storage.setItem(
      key,
      JSON.stringify({
        v: 2,
        data: {
          ids: [],
          expired: [],
          cleared: { [CONV]: FAR, other: FAR },
          clearedAt: { other: 700 },
        },
      }),
    );
    const deleted = new DeletedMessages(
      storage,
      () => SCOPE,
      () => 900,
    );
    expect(deleted.clearedUpTo(CONV)).toBe(900);
    expect(deleted.clearedUpTo('other' as ConversationId)).toBe(700);
    // Normalised on disk: a later load with a later clock does not widen it.
    const again = new DeletedMessages(
      storage,
      () => SCOPE,
      () => FAR,
    );
    expect(again.clearedUpTo(CONV)).toBe(900);
  });

  it('a slow local clock at load never lowers a mark, and a later load does not either', () => {
    const storage = createMemoryStorage();
    new DeletedMessages(
      storage,
      () => SCOPE,
      () => 10_000,
    ).clearUpTo(CONV, 9_000);
    const slow = new DeletedMessages(
      storage,
      () => SCOPE,
      () => 500,
    );
    expect(slow.clearedUpTo(CONV)).toBe(9_000);
    const fixed = new DeletedMessages(
      storage,
      () => SCOPE,
      () => 20_000,
    );
    expect(fixed.clearedUpTo(CONV)).toBe(9_000);
  });

  it('a local clock more than a day behind at load never lowers a mark either', () => {
    const storage = createMemoryStorage();
    const REAL = Date.UTC(2026, 11, 1);
    new DeletedMessages(
      storage,
      () => SCOPE,
      () => REAL,
    ).clearUpTo(CONV, REAL - 5_000);
    // A dead clock battery or a resumed VM: this device thinks it is days earlier.
    const behind = new DeletedMessages(
      storage,
      () => SCOPE,
      () => REAL - 5 * 24 * 60 * 60 * 1000,
    );
    expect(behind.clearedUpTo(CONV)).toBe(REAL - 5_000);
    const fixed = new DeletedMessages(
      storage,
      () => SCOPE,
      () => REAL + 60_000,
    );
    expect(fixed.clearedUpTo(CONV)).toBe(REAL - 5_000);
  });

  it('a synced delete keeps the server time when the local clock is behind it', () => {
    const { deleted } = storageAndDeleted();
    const slow = new DeletedMessages(
      createMemoryStorage(),
      () => SCOPE,
      () => 1_000_000,
    );
    slow.clearUpTo(CONV, 1_500_000, 2_000_000);
    expect(slow.clearedUpTo(CONV)).toBe(1_500_000);
    slow.clearUpTo('other' as ConversationId, 3_000_000, 2_000_000);
    expect(slow.clearedUpTo('other' as ConversationId)).toBe(2_000_000);
    expect(deleted.clearedUpTo(CONV)).toBeUndefined();
  });

  it('still clamps a mark far past the local clock, and one past its write time', () => {
    const storage = createMemoryStorage();
    const key = `${DELETED_MESSAGES_KEY_PREFIX}:${SCOPE}`;
    storage.setItem(
      key,
      JSON.stringify({
        v: 2,
        data: {
          ids: [],
          expired: [],
          cleared: { [CONV]: Date.UTC(2100, 0, 1), other: 5_000 },
          clearedAt: { other: 4_000 },
        },
      }),
    );
    const deleted = new DeletedMessages(
      storage,
      () => SCOPE,
      () => 1_000,
    );
    expect(deleted.clearedUpTo(CONV)).toBe(1_000);
    expect(deleted.clearedUpTo('other' as ConversationId)).toBe(4_000);
  });

  it('keeps chat-delete tombstones in a budget of their own', () => {
    const { storage, deleted } = storageAndDeleted();
    const single = messageId('s', 1);
    deleted.addMessages([single]);
    const chat = Array.from({ length: MAX_CHAT_TOMBSTONES + 5 }, (_, i) => messageId('c', i + 1));
    // Newest first, as a chat delete reports them.
    deleted.addChatMessages([...chat].reverse());
    const again = new DeletedMessages(storage, () => SCOPE);
    expect(again.isTombstoned(single)).toBe(true);
    expect(again.isTombstoned(messageId('c', 5))).toBe(false);
    expect(again.isTombstoned(messageId('c', 6))).toBe(true);
    expect(again.isTombstoned(messageId('c', MAX_CHAT_TOMBSTONES + 5))).toBe(true);
    // Many chat deletes never evict single-message deletes.
    for (let n = 0; n < 5; n++)
      deleted.addChatMessages(
        Array.from({ length: 1_000 }, (_, i) => messageId(`x${n}`, i + 1)).reverse(),
      );
    expect(deleted.isTombstoned(single)).toBe(true);
    const size = storage.getItem(`${DELETED_MESSAGES_KEY_PREFIX}:${SCOPE}`)?.length ?? 0;
    expect(size).toBeLessThan(250_000);
  });

  it('is bounded: the oldest single entries go first', () => {
    const { deleted } = storageAndDeleted();
    const ids = Array.from({ length: MAX_DELETED_MESSAGES + 3 }, (_, i) => messageId('a', i + 1));
    deleted.addMessages(ids);
    const probe = (sentAt: number) =>
      deleted.isDeleted({ id: messageId('a', sentAt), conversationId: CONV, sentAt: 0 });
    expect(probe(1)).toBe(false);
    expect(probe(3)).toBe(false);
    expect(probe(4)).toBe(true);
    expect(probe(MAX_DELETED_MESSAGES + 3)).toBe(true);
  });

  it('stays small once sealed at its bound, so it cannot crowd out the other stored keys', async () => {
    const underlying = createMemoryStorage();
    const storage = await hydrateKeyValue(
      await webCryptoCipher(crypto.getRandomValues(new Uint8Array(32))),
      underlying,
    );
    const deleted = new DeletedMessages(storage, () => SCOPE);
    // Ids as real ones look: an account uuid and a sent time in milliseconds.
    const author = '0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d';
    deleted.addMessages(
      Array.from({ length: MAX_DELETED_MESSAGES + 10 }, (_, i) => messageId(author, NOW + i)),
    );
    deleted.addExpired(
      Array.from({ length: MAX_EXPIRED_MESSAGES + 10 }, (_, i) => messageId(author, NOW * 2 + i)),
    );
    deleted.addChatMessages(
      Array.from({ length: MAX_CHAT_TOMBSTONES + 10 }, (_, i) => messageId(author, NOW * 3 + i)),
    );
    await storage.flush();
    let sealed = 0;
    for (const key of underlying.keys?.() ?? []) sealed += underlying.getItem(key)?.length ?? 0;
    expect(sealed).toBeGreaterThan(0);
    expect(sealed).toBeLessThan(950_000);
  });

  it('keeps expired ids apart: filling their list never drops a delete the user made', () => {
    const { deleted } = storageAndDeleted();
    deleted.addMessages([messageId('mine', 1)]);
    deleted.addExpired(
      Array.from({ length: MAX_EXPIRED_MESSAGES + 5 }, (_, i) => messageId('gone', i + 1)),
    );
    const probe = (author: string, sentAt: number) =>
      deleted.isDeleted({ id: messageId(author, sentAt), conversationId: CONV, sentAt: 0 });
    expect(probe('mine', 1)).toBe(true);
    // Its own bound: the oldest expired ids go.
    expect(probe('gone', 5)).toBe(false);
    expect(probe('gone', 6)).toBe(true);
    expect(probe('gone', MAX_EXPIRED_MESSAGES + 5)).toBe(true);
  });

  it('reads a version 1 record: its ids are the user’s deletes', () => {
    const storage = createMemoryStorage({
      [`${DELETED_MESSAGES_KEY_PREFIX}:${SCOPE}`]: JSON.stringify({
        v: 1,
        data: { ids: [messageId('old', 1)], cleared: { [CONV]: 50 } },
      }),
    });
    const deleted = new DeletedMessages(storage, () => SCOPE);
    expect(deleted.isDeleted({ id: messageId('old', 1), conversationId: CONV, sentAt: 99 })).toBe(
      true,
    );
    expect(deleted.clearedUpTo(CONV)).toBe(50);
    deleted.addExpired([messageId('gone', 1)]);
    const raw = JSON.parse(
      storage.getItem(`${DELETED_MESSAGES_KEY_PREFIX}:${SCOPE}`) as string,
    ) as {
      v: number;
      data: { ids: string[]; expired: string[] };
    };
    expect(raw.v).toBe(2);
    expect(raw.data.ids).toEqual([messageId('old', 1)]);
    expect(raw.data.expired).toEqual([messageId('gone', 1)]);
  });

  it('survives a damaged record and a record under another account', () => {
    const storage = createMemoryStorage({
      [`${DELETED_MESSAGES_KEY_PREFIX}:${SCOPE}`]: '{not json',
    });
    const deleted = new DeletedMessages(storage, () => SCOPE);
    expect(deleted.keep(archive(2))).toHaveLength(2);
    deleted.addMessages([messageId('alice', 1)]);
    const other = new DeletedMessages(storage, () => 'signal-cli:+15557654321');
    expect(other.keep(archive(2))).toHaveLength(2);
  });
});

describe('a message deleted for me does not come back from the archive', () => {
  it('older-page backfill: deleting the oldest message, then paging older', async () => {
    const all = archive(6);
    const repository = new MemoryMessageRepository();
    await seedLocal(repository, all.slice(3));
    const stores = createStores();
    const { deleted } = storageAndDeleted();
    const service = history(repository, stores, new FakeArchive(all), deleted);
    await service.open(CONV);
    expect(windowSentAts(stores)).toEqual([4, 5, 6]);
    await sender(repository, stores, deleted).deleteForMe(CONV, all[3]!);

    await service.loadOlder(CONV);

    expect(windowSentAts(stores)).not.toContain(4);
    expect(await repository.get(all[3]!.id)).toBeUndefined();
    expect(await sentAts(repository)).toEqual([2, 3, 5, 6]);
  });

  it('also after a restart: the record is persisted', async () => {
    const all = archive(6);
    const repository = new MemoryMessageRepository();
    await seedLocal(repository, all.slice(3));
    const { storage, deleted } = storageAndDeleted();
    await sender(repository, createStores(), deleted).deleteForMe(CONV, all[3]!);

    const restarted = new DeletedMessages(storage, () => SCOPE);
    const stores = createStores();
    await history(repository, stores, new FakeArchive(all), restarted).open(CONV);

    expect(await repository.get(all[3]!.id)).toBeUndefined();
    expect(windowSentAts(stores)).not.toContain(4);
    expect(await sentAts(repository)).toEqual([3, 5, 6]);
  });

  it('a page of nothing but deleted messages does not end the paging', async () => {
    const all = archive(8);
    const repository = new MemoryMessageRepository();
    await seedLocal(repository, all.slice(6));
    const { deleted } = storageAndDeleted();
    deleted.addMessages(all.slice(3, 6).map((m) => m.id));
    const stores = createStores();
    const service = history(repository, stores, new FakeArchive(all), deleted);
    await service.open(CONV);

    expect(await sentAts(repository)).toEqual([3, 7, 8]);
    expect(windowSentAts(stores)).toContain(3);
  });

  it('the background import skips it', async () => {
    const all = archive(5);
    const repository = new MemoryMessageRepository();
    await seedLocal(repository, all.slice(3));
    const { storage, deleted } = storageAndDeleted();
    await sender(repository, createStores(), deleted).deleteForMe(CONV, all[3]!);

    await importer(repository, createStores(), storage, new FakeArchive(all), deleted).start();

    expect(await sentAts(repository)).toEqual([1, 2, 3, 5]);
  });

  it('a synced delete for a message that is not imported yet is kept for the import', async () => {
    const all = archive(5);
    const repository = new MemoryMessageRepository();
    const stores = createStores();
    const { storage, deleted } = storageAndDeleted();
    await deleteSync(repository, stores, deleted).apply({
      messages: [{ conversationId: CONV, authorId: 'alice', sentAt: 2 }],
      conversations: [],
    });

    await importer(repository, stores, storage, new FakeArchive(all), deleted).start();

    expect(await sentAts(repository)).toEqual([1, 3, 4, 5]);
  });

  it('a chat delete whose anchor is missing keeps everything up to it out of the import', async () => {
    const all = archive(5);
    const repository = new MemoryMessageRepository();
    const stores = createStores();
    const { storage, deleted } = storageAndDeleted();
    await deleteSync(repository, stores, deleted).apply({
      messages: [],
      conversations: [
        {
          conversationId: CONV,
          mostRecent: [{ authorId: 'alice', sentAt: 3 }],
          mostRecentNonExpiring: [],
          isFullDelete: true,
        },
      ],
    });

    await importer(repository, stores, storage, new FakeArchive(all), deleted).start();

    expect(await sentAts(repository)).toEqual([4, 5]);
  });

  it('a chat delete whose anchor is here removes up to it, and the archive does not refill it', async () => {
    const all = archive(5);
    const repository = new MemoryMessageRepository();
    await seedLocal(repository, all.slice(2));
    const stores = createStores();
    const { storage, deleted } = storageAndDeleted();
    await deleteSync(repository, stores, deleted).apply({
      messages: [],
      conversations: [
        {
          conversationId: CONV,
          mostRecent: [{ authorId: 'alice', sentAt: 4 }],
          mostRecentNonExpiring: [],
          isFullDelete: false,
        },
      ],
    });
    expect(await sentAts(repository)).toEqual([5]);

    await importer(repository, stores, storage, new FakeArchive(all), deleted).start();

    expect(await sentAts(repository)).toEqual([5]);
  });

  it('a purged disappearing message does not come back either', async () => {
    const all = archive(4);
    const repository = new MemoryMessageRepository();
    await seedLocal(repository, [{ ...all[3]!, expiresAt: NOW - 1 }]);
    const stores = createStores();
    const { storage, deleted } = storageAndDeleted();
    const scheduler = new ManualScheduler(NOW);
    const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
    const expiry = new ExpiryService({
      backend,
      repository,
      stores,
      clock: scheduler,
      scheduler,
      deleted,
    });
    expect(await expiry.purgeExpired()).toBe(1);

    await importer(repository, stores, storage, new FakeArchive(all), deleted).start();

    expect(await sentAts(repository)).toEqual([1, 2, 3]);
  });

  it('the first-sight seed of an emptied chat skips it', async () => {
    const scheduler = new ManualScheduler(NOW);
    const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
    backend.capabilities.setFeature('deleteSync', false);
    const repository = new MemoryMessageRepository();
    const stores = createStores();
    const { storage, deleted } = storageAndDeleted();
    const start = async () => {
      const sync = new SyncService({
        backend,
        repository,
        stores,
        clock: scheduler,
        scheduler,
        receipts: new ReceiptBuffer(),
        deleted,
        onError: vi.fn(),
      });
      await sync.start();
      return sync;
    };
    await start();
    const conv = backend.world.conversationIds.get('crux')!;
    const send = new SendService({
      backend,
      repository,
      stores,
      clock: scheduler,
      deleted,
    });
    for (const m of await repository.page(conv, { limit: 5_000 })) await send.deleteForMe(conv, m);
    expect(await repository.count(conv)).toBe(0);

    const again = new DeletedMessages(storage, () => SCOPE);
    const second = new SyncService({
      backend,
      repository,
      stores: createStores(),
      clock: scheduler,
      scheduler,
      receipts: new ReceiptBuffer(),
      deleted: again,
      onError: vi.fn(),
    });
    await second.start();

    expect(await repository.count(conv)).toBe(0);
  });

  it('a synced chat delete is noted, and a message that arrives after it still shows', async () => {
    const scheduler = new ManualScheduler(NOW);
    const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
    const repository = new MemoryMessageRepository();
    const stores = createStores();
    const { deleted } = storageAndDeleted();
    const sync = new SyncService({
      backend,
      repository,
      stores,
      clock: scheduler,
      scheduler,
      receipts: new ReceiptBuffer(),
      deleted,
      onError: vi.fn(),
    });
    await sync.start();
    const conv = backend.world.conversationIds.get('crux')!;
    const peer = backend.world.conversations
      .get(conv)!
      .memberIds.find((m) => m !== backend.world.self.id)!;

    backend.deliverDeleteForMe({
      messages: [],
      conversations: [
        {
          conversationId: conv,
          mostRecent: [{ authorId: peer, sentAt: NOW - 1_000 }],
          mostRecentNonExpiring: [],
          isFullDelete: true,
        },
      ],
    });
    await sync.idle();
    expect(deleted.clearedUpTo(conv)).toBe(NOW - 1_000);

    backend.deliver({
      id: messageId(peer, NOW + 5),
      conversationId: conv,
      authorId: peer,
      sentAt: NOW + 5,
      receivedAt: NOW + 5,
      body: 'new',
      ranges: [],
      attachments: [],
      reactions: [],
      status: 'read',
      kind: 'normal',
    });
    await sync.idle();
    expect(await repository.get(messageId(peer, NOW + 5))).toBeDefined();
  });
});
