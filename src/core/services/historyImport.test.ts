import { describe, expect, it, vi } from 'vitest';
import type { HistoryPage, HistoryQuery } from '@/core/backend';
import { FeatureStore } from '@/core/backend/features';
import { directConversationId, messageId, type ConversationId, type Message } from '@/core/domain';
import { systemScheduler, type Clock } from '@/core/lib';
import {
  createMemoryStorage,
  MemoryMessageRepository,
  type KeyValueStorage,
  type MessageRepository,
} from '@/core/persistence';
import { createStores, type Stores } from '@/core/stores';
import { withFrozenPrototype } from '@/test/frozenPrototype';
import {
  HISTORY_IMPORT_KEY_PREFIX,
  HistoryImportService,
  type HistoryImportServiceDeps,
  parseState,
} from './historyImport';
import { PendingOpsBuffer } from './PendingOpsBuffer';

const NOW = Date.UTC(2026, 8, 30, 15, 30);
const SCOPE = 'signal-cli:+15551234567';

/** A conversation's archive: oldest to newest, each with a stable cursor. */
function archive(conversationId: ConversationId, authorId: string, count: number): Message[] {
  return Array.from({ length: count }, (_, i) => ({
    id: messageId(authorId, i + 1),
    conversationId,
    authorId,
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

/**
 * Minimal fake backend: only the two capabilities HistoryImportService uses.
 * Each conversation's full archive is handed in oldest-to-newest; fetchHistory
 * serves it the way the real adapter does (newest page first, walking older
 * pages by cursor).
 */
class FakeHistoryBackend {
  readonly capabilities = new FeatureStore(['history', 'historyArchive']);
  calls: { conversationId: ConversationId; query: HistoryQuery }[] = [];
  failConversation: ConversationId | null = null;
  /** Serves these instead of the archive, for a backend that misbehaves. */
  serve: ((conversationId: ConversationId) => HistoryPage | undefined) | null = null;

  constructor(
    public archiveId: string | null,
    readonly chats: Map<ConversationId, Message[]>,
  ) {}

  getHistoryArchiveId(): Promise<string | null> {
    return Promise.resolve(this.archiveId);
  }

  fetchHistory(conversationId: ConversationId, query: HistoryQuery): Promise<HistoryPage> {
    this.calls.push({ conversationId, query });
    if (this.failConversation === conversationId) {
      return Promise.reject(new Error('archive unavailable'));
    }
    const served = this.serve?.(conversationId);
    if (served) return Promise.resolve(served);
    const all = this.chats.get(conversationId) ?? [];
    let endExclusive = all.length;
    if (query.beforeCursor !== undefined) {
      const index = all.findIndex((m) => m.historyCursor === query.beforeCursor);
      endExclusive = index === -1 ? 0 : index;
    }
    const start = Math.max(0, endExclusive - query.limit);
    return Promise.resolve({ messages: all.slice(start, endExclusive), hasMoreBefore: start > 0 });
  }
}

const clock: Clock = { now: () => NOW };

const CONV_A = directConversationId('alice');
const CONV_B = directConversationId('bob');

function seedConversations(stores: Stores, ids: ConversationId[]): void {
  stores.conversations.getState().upsertMany(
    ids.map((id) => ({
      id,
      kind: 'direct' as const,
      title: id,
      memberIds: [],
      adminIds: [],
      expireTimerSec: 0,
      lastActivityAt: 0,
    })),
  );
}

interface Harness {
  backend: FakeHistoryBackend;
  repository: MessageRepository;
  stores: Stores;
  storage: KeyValueStorage;
  onErrors: unknown[];
}

function harness(
  overrides: Partial<{
    archiveId: string | null;
    chats: Map<ConversationId, Message[]>;
    storage: KeyValueStorage;
    stores: Stores;
    repository: MessageRepository;
  }> = {},
): Harness {
  const backend = new FakeHistoryBackend(
    'archiveId' in overrides ? (overrides.archiveId ?? null) : 'archive-1',
    overrides.chats ?? new Map<ConversationId, Message[]>(),
  );
  const repository = overrides.repository ?? new MemoryMessageRepository();
  const stores = overrides.stores ?? createStores();
  stores.session.getState().markSynced();
  const storage = overrides.storage ?? createMemoryStorage();
  return { backend, repository, stores, storage, onErrors: [] };
}

function service(
  h: Harness,
  options: {
    pageSize?: number;
    pendingOps?: PendingOpsBuffer;
    onStoredChanged?: HistoryImportServiceDeps['onStoredChanged'];
  } = {},
): HistoryImportService {
  return new HistoryImportService({
    ...(options.onStoredChanged ? { onStoredChanged: options.onStoredChanged } : {}),
    ...(options.pendingOps ? { pendingOps: options.pendingOps } : {}),
    backend: h.backend,
    repository: h.repository,
    stores: h.stores,
    storage: h.storage,
    scope: () => SCOPE,
    clock,
    scheduler: systemScheduler,
    yieldMs: 0,
    retryMs: 0,
    pageSize: options.pageSize ?? 2,
    onError: (error) => {
      h.onErrors.push(error);
    },
  });
}

describe('HistoryImportService', () => {
  it('pages every conversation to completion', async () => {
    const chats = new Map([
      [CONV_A, archive(CONV_A, 'alice', 5)],
      [CONV_B, archive(CONV_B, 'bob', 3)],
    ]);
    const h = harness({ chats });
    seedConversations(h.stores, [CONV_A, CONV_B]);

    await service(h).start();

    expect(await h.repository.count(CONV_A)).toBe(5);
    expect(await h.repository.count(CONV_B)).toBe(3);
    expect(h.stores.session.getState().historyImport).toMatchObject({
      status: 'done',
      percent: 100,
      imported: 8,
      error: null,
    });
  });

  it('applies a delete held for a message the import brings in', async () => {
    const chat = archive(CONV_A, 'alice', 3);
    const h = harness({ chats: new Map([[CONV_A, chat]]) });
    seedConversations(h.stores, [CONV_A]);
    const pendingOps = new PendingOpsBuffer();
    pendingOps.hold(chat[1]!.id, (m) => ({ ...m, deleted: true, body: '' }), NOW);

    await service(h, { pendingOps }).start();

    expect((await h.repository.get(chat[1]!.id))?.deleted).toBe(true);
    expect((await h.repository.get(chat[0]!.id))?.deleted).toBeUndefined();
    expect(pendingOps.size).toBe(0);
  });

  it('waiting for the session to be ready leaves no subscription behind, even after stop', async () => {
    const h = harness({ chats: new Map([[CONV_A, archive(CONV_A, 'alice', 2)]]) });
    h.stores.session.getState().markStopped();
    let live = 0;
    const subscribe = h.stores.session.subscribe.bind(h.stores.session);
    h.stores.session.subscribe = (listener) => {
      live += 1;
      const off = subscribe(listener);
      let released = false;
      return () => {
        if (!released) live -= 1;
        released = true;
        off();
      };
    };
    const svc = service(h);
    const running = svc.start();
    // Each session change ends one wait and starts the next.
    for (let i = 0; i < 3; i += 1) {
      h.stores.session.getState().setCatchingUp(i % 2 === 0);
      await Promise.resolve();
    }
    expect(live).toBe(1);
    await svc.stop();
    await running;
    expect(live).toBe(0);
  });

  it('nothing to import when the backend has no archive', async () => {
    const h = harness({ archiveId: null });
    seedConversations(h.stores, [CONV_A]);

    await service(h).start();

    expect(await h.repository.count(CONV_A)).toBe(0);
    expect(h.stores.session.getState().historyImport.status).toBe('idle');
  });

  it('never asks a backend without an archive feature', async () => {
    const h = harness();
    h.backend.capabilities.set([]);
    const asked = vi.spyOn(h.backend, 'getHistoryArchiveId');
    seedConversations(h.stores, [CONV_A]);

    await service(h).start();

    expect(asked).not.toHaveBeenCalled();
    expect(h.backend.calls).toEqual([]);
    expect(h.stores.session.getState().historyImport.status).toBe('idle');
  });

  it('resumes from the persisted cursor instead of refetching finished conversations', async () => {
    const chats = new Map([
      [CONV_A, archive(CONV_A, 'alice', 4)],
      [CONV_B, archive(CONV_B, 'bob', 4)],
    ]);
    const h = harness({ chats });
    seedConversations(h.stores, [CONV_A, CONV_B]);

    // First run: B fails partway, after A has already finished.
    h.backend.failConversation = CONV_B;
    await service(h).start();
    expect(await h.repository.count(CONV_A)).toBe(4);
    expect(await h.repository.count(CONV_B)).toBe(0);
    expect(h.stores.session.getState().historyImport.status).toBe('failed');

    // Second run (a fresh instance, same storage/repository): A must not be
    // refetched; B resumes from its own persisted cursor.
    h.backend.failConversation = null;
    h.backend.calls = [];
    await service(h).start();

    expect(await h.repository.count(CONV_A)).toBe(4);
    expect(await h.repository.count(CONV_B)).toBe(4);
    expect(h.backend.calls.every((c) => c.conversationId !== CONV_A)).toBe(true);
    expect(h.stores.session.getState().historyImport.status).toBe('done');
  });

  it('is idempotent against messages already in the repository', async () => {
    const chats = new Map([[CONV_A, archive(CONV_A, 'alice', 5)]]);
    const h = harness({ chats });
    seedConversations(h.stores, [CONV_A]);

    // Simulate the live/seed path having already stored the newest message
    // with its own seq, before the import ever runs.
    const preExisting = { ...chats.get(CONV_A)![4]!, seq: 42 };
    await h.repository.upsert(preExisting, (existing) => existing);

    await service(h).start();

    expect(await h.repository.count(CONV_A)).toBe(5);
    const stored = await h.repository.get(preExisting.id);
    // The existing row's seq must survive the import untouched.
    expect(stored?.seq).toBe(42);
  });

  it('keeps imported disappearing-message metadata as the backend provides it', async () => {
    const pending: Message = {
      ...archive(CONV_A, 'alice', 1)[0]!,
      expiresAfterReadMs: 60_000,
    };
    const chats = new Map([[CONV_A, [pending]]]);
    const h = harness({ chats });
    seedConversations(h.stores, [CONV_A]);

    await service(h).start();

    const stored = await h.repository.get(pending.id);
    expect(stored?.expiresAfterReadMs).toBe(60_000);
    expect(stored?.expiresAt).toBeUndefined();
  });

  it('pauses while catching up and resumes once it clears', async () => {
    const chats = new Map([[CONV_A, archive(CONV_A, 'alice', 2)]]);
    const h = harness({ chats });
    h.stores.session.getState().setCatchingUp(true);
    seedConversations(h.stores, [CONV_A]);

    const run = service(h).start();
    await new Promise((r) => setTimeout(r, 20));
    expect(await h.repository.count(CONV_A)).toBe(0);
    expect(h.stores.session.getState().historyImport.status).not.toBe('done');

    h.stores.session.getState().setCatchingUp(false);
    await run;

    expect(await h.repository.count(CONV_A)).toBe(2);
    expect(h.stores.session.getState().historyImport.status).toBe('done');
  });

  it('does not touch stores other than session (no notifications, no sidebar churn)', async () => {
    const chats = new Map([[CONV_A, archive(CONV_A, 'alice', 3)]]);
    const h = harness({ chats });
    seedConversations(h.stores, [CONV_A]);
    const before = h.stores.conversations.getState();
    let conversationsChanged = 0;
    let messagesChanged = 0;
    h.stores.conversations.subscribe(() => {
      conversationsChanged++;
    });
    h.stores.messages.subscribe(() => {
      messagesChanged++;
    });

    await service(h).start();

    expect(conversationsChanged).toBe(0);
    expect(messagesChanged).toBe(0);
    expect(h.stores.conversations.getState()).toBe(before);
    expect(h.stores.conversations.getState().byId[CONV_A]?.lastActivityAt).toBe(0);
  });

  it('fails, reports the error, then resumes cleanly on retry', async () => {
    const chats = new Map([[CONV_A, archive(CONV_A, 'alice', 2)]]);
    const h = harness({ chats });
    seedConversations(h.stores, [CONV_A]);
    h.backend.failConversation = CONV_A;
    const svc = service(h);

    await svc.start();
    expect(h.stores.session.getState().historyImport.status).toBe('failed');
    expect(h.onErrors.length).toBe(1);

    h.backend.failConversation = null;
    await svc.retry();

    expect(h.stores.session.getState().historyImport.status).toBe('done');
    expect(await h.repository.count(CONV_A)).toBe(2);
  });

  it('ends a conversation whose pages stop advancing with a reported failure, without looping', async () => {
    const stuck = archive(CONV_A, 'alice', 1)[0]!;
    const h = harness({ chats: new Map([[CONV_B, archive(CONV_B, 'bob', 2)]]) });
    seedConversations(h.stores, [CONV_A, CONV_B]);
    h.backend.serve = (id) =>
      id === CONV_A ? { messages: [stuck], hasMoreBefore: true } : undefined;
    await service(h).start();

    expect(h.backend.calls.filter((c) => c.conversationId === CONV_A).length).toBeLessThanOrEqual(
      3,
    );
    expect(h.stores.session.getState().historyImport.status).toBe('failed');
    expect(h.onErrors).toHaveLength(1);
    expect(await h.repository.count(CONV_B)).toBe(2);
  });

  it('skips a conversation that keeps failing, imports the rest, and retries it on retry()', async () => {
    const chats = new Map([
      [CONV_A, archive(CONV_A, 'alice', 3)],
      [CONV_B, archive(CONV_B, 'bob', 3)],
    ]);
    const h = harness({ chats });
    seedConversations(h.stores, [CONV_A, CONV_B]);
    h.backend.failConversation = CONV_A;
    const svc = service(h);

    await svc.start();
    expect(h.backend.calls.filter((c) => c.conversationId === CONV_A).length).toBeLessThanOrEqual(
      3,
    );
    expect(await h.repository.count(CONV_B)).toBe(3);
    expect(await h.repository.count(CONV_A)).toBe(0);
    const progress = h.stores.session.getState().historyImport;
    expect(progress.status).toBe('failed');
    expect(progress.error).toContain('1 chat');
    expect(h.onErrors).toHaveLength(1);

    h.backend.failConversation = null;
    h.backend.calls = [];
    await svc.retry();
    expect(h.backend.calls.every((c) => c.conversationId === CONV_A)).toBe(true);
    expect(await h.repository.count(CONV_A)).toBe(3);
    expect(h.stores.session.getState().historyImport.status).toBe('done');
  });

  it('reset() clears the persisted record so a cleared repository re-imports', async () => {
    const chats = new Map([[CONV_A, archive(CONV_A, 'alice', 2)]]);
    const h = harness({ chats });
    seedConversations(h.stores, [CONV_A]);

    const first = service(h);
    await first.start();
    expect(h.stores.session.getState().historyImport.status).toBe('done');

    // "Clear history": the repository is wiped and the import is reset so
    // it runs again against the (still-intact) archive.
    await h.repository.clear();
    first.reset();
    expect(h.stores.session.getState().historyImport).toMatchObject({
      status: 'idle',
      imported: 0,
    });

    const second = service(h);
    await second.start();
    expect(h.stores.session.getState().historyImport.status).toBe('done');
    expect(await h.repository.count(CONV_A)).toBe(2);
  });

  describe('reset() while a page is being fetched', () => {
    const KEY = `snowdrop.historyImport:${SCOPE}`;
    /** Holds the first page request until released. */
    function gateFirstPage(h: Harness): { release: () => void; reached: Promise<void> } {
      const fetchHistory = h.backend.fetchHistory.bind(h.backend);
      let release!: () => void;
      const gate = new Promise<void>((resolve) => {
        release = resolve;
      });
      let arrive!: () => void;
      const reached = new Promise<void>((resolve) => {
        arrive = resolve;
      });
      let first = true;
      vi.spyOn(h.backend, 'fetchHistory').mockImplementation(async (...args) => {
        const page = await fetchHistory(...args);
        if (first) {
          first = false;
          arrive();
          await gate;
        }
        return page;
      });
      return { release, reached };
    }

    it('lets the old run write nothing after the reset', async () => {
      const chats = new Map([[CONV_A, archive(CONV_A, 'alice', 6)]]);
      const h = harness({ chats });
      seedConversations(h.stores, [CONV_A]);
      const { release, reached } = gateFirstPage(h);
      const svc = service(h);
      const run = svc.start();
      await reached;
      await h.repository.clear();
      svc.reset();
      release();
      await run;
      expect(h.storage.getItem(KEY)).toBeNull();
      expect(await h.repository.count(CONV_A)).toBe(0);
      expect(h.stores.session.getState().historyImport.status).toBe('idle');
    });

    it('starts from scratch when started again while the old run unwinds', async () => {
      const chats = new Map([[CONV_A, archive(CONV_A, 'alice', 6)]]);
      const h = harness({ chats });
      seedConversations(h.stores, [CONV_A]);
      const { release, reached } = gateFirstPage(h);
      const svc = service(h);
      const old = svc.start();
      await reached;
      await h.repository.clear();
      svc.reset();
      const again = svc.start();
      release();
      await Promise.all([old, again]);
      expect(h.stores.session.getState().historyImport.status).toBe('done');
      expect(await h.repository.count(CONV_A)).toBe(6);
      // The newest page was asked for again by the new run, not skipped by the old run's progress.
      expect(h.backend.calls.filter((c) => c.query.beforeCursor === undefined)).toHaveLength(2);
    });
  });

  describe('a message request the user deleted', () => {
    it('is never imported from the archive, even while still listed', async () => {
      const chats = new Map([
        [CONV_A, archive(CONV_A, 'alice', 5)],
        [CONV_B, archive(CONV_B, 'bob', 3)],
      ]);
      const h = harness({ chats });
      seedConversations(h.stores, [CONV_A, CONV_B]);
      h.stores.local.getState().markDeleted(CONV_A, NOW);

      await service(h).start();

      expect(await h.repository.count(CONV_A)).toBe(0);
      expect(await h.repository.count(CONV_B)).toBe(3);
      expect(h.backend.calls.every((c) => c.conversationId !== CONV_A)).toBe(true);
      expect(h.stores.session.getState().historyImport.status).toBe('done');
    });

    it('is not re-added when it is deleted while a page is being fetched', async () => {
      const chats = new Map([[CONV_A, archive(CONV_A, 'alice', 5)]]);
      const h = harness({ chats });
      seedConversations(h.stores, [CONV_A]);
      const fetch = h.backend.fetchHistory.bind(h.backend);
      h.backend.fetchHistory = async (id, query) => {
        const page = await fetch(id, query);
        h.stores.local.getState().markDeleted(CONV_A, NOW);
        return page;
      };

      await service(h).start();

      expect(await h.repository.count(CONV_A)).toBe(0);
      expect(h.backend.calls).toHaveLength(1);
      expect(h.stores.session.getState().historyImport.status).toBe('done');
    });

    it('stays out of a later pass after the sender writes again and it is listed', async () => {
      const chats = new Map([
        [CONV_A, archive(CONV_A, 'alice', 5)],
        [CONV_B, archive(CONV_B, 'bob', 3)],
      ]);
      const h = harness({ chats });
      // A was deleted and is no longer listed; B fails, so the run is resumed.
      seedConversations(h.stores, [CONV_B]);
      h.stores.local.getState().markDeleted(CONV_A, NOW);
      h.backend.failConversation = CONV_B;
      await service(h).start();
      expect(h.stores.session.getState().historyImport.status).toBe('failed');

      // The sender writes again: the request is listed once more.
      h.stores.local.getState().clearDeleted(CONV_A);
      seedConversations(h.stores, [CONV_A]);
      h.backend.failConversation = null;
      h.backend.calls = [];
      await service(h).start();

      expect(h.backend.calls.every((c) => c.conversationId !== CONV_A)).toBe(true);
      expect(await h.repository.count(CONV_A)).toBe(0);
      expect(await h.repository.count(CONV_B)).toBe(3);
    });
  });
});

describe('stored import state', () => {
  it('parses conversation keys that Object.prototype already has, under a frozen prototype', () => {
    const state = withFrozenPrototype(() =>
      parseState({
        archiveId: 'a',
        status: 'importing',
        imported: 1,
        startedAt: 2,
        conversations: { constructor: { done: true }, toString: { done: false, cursor: 'c' } },
      }),
    );
    expect(state?.conversations.constructor).toEqual({ done: true });
    expect(Object.keys(state?.conversations ?? {}).sort()).toEqual(['constructor', 'toString']);
  });
});

/**
 * Linking the same account again, when the phone sends its history again: signal-cli has a new
 * archive over messages Snowdrop already stores. `GAP` messages were sent while unlinked.
 */
describe('a history import over stored messages, after linking the same account again', () => {
  const again = (conversationId: ConversationId, count: number): Message[] =>
    archive(conversationId, 'alice', count).map((m, i) => ({
      ...m,
      historyCursor: `archive-2:${i + 1}`,
    }));

  /** Four messages stored before the device was removed, then an archive with `count`. */
  async function relinked(count: number, change: (m: Message[]) => void = () => {}) {
    const stored = archive(CONV_A, 'alice', 4);
    const newer = again(CONV_A, count);
    change(newer);
    const h = harness({ archiveId: 'archive-2', chats: new Map([[CONV_A, newer]]) });
    seedConversations(h.stores, [CONV_A]);
    await h.repository.upsertMany(
      [
        stored[0]!,
        { ...stored[1]!, body: 'edited here', editedAt: 100, edits: 1 },
        { ...stored[2]!, reactions: [{ authorId: 'me', emoji: '+', at: 50 }], pinned: true },
        stored[3]!,
      ],
      { backfill: false, merge: (_, incoming) => incoming },
    );
    await service(h).start();
    return h;
  }

  it('merges: nothing is duplicated, and edits, reactions and pins already stored stay', async () => {
    const h = await relinked(6);
    expect(await h.repository.count(CONV_A)).toBe(6);
    expect((await h.repository.get(messageId('alice', 2)))?.body).toBe('edited here');
    expect(await h.repository.get(messageId('alice', 3))).toMatchObject({
      pinned: true,
      reactions: [{ emoji: '+' }],
    });
  });

  it('removes what was deleted for everyone while unlinked, content and all', async () => {
    const h = await relinked(4, (m) => {
      m[0] = { ...m[0]!, body: '', deleted: true };
    });
    const gone = await h.repository.get(messageId('alice', 1));
    expect(gone).toMatchObject({ deleted: true, body: '' });
  });

  // The old archive is gone once a new one is imported: whatever still points into it is dead.
  it('points stored messages and their archive attachments at the new archive', async () => {
    const file = (archiveId: string) => ({
      id: `history:${archiveId}:1:attachment:0`,
      kind: 'file' as const,
      contentType: 'text/plain',
      size: 3,
    });
    const h = harness({
      archiveId: 'archive-2',
      chats: new Map([
        [CONV_A, again(CONV_A, 1).map((m) => ({ ...m, attachments: [file('archive-2')] }))],
      ]),
    });
    seedConversations(h.stores, [CONV_A]);
    await h.repository.upsertMany(
      archive(CONV_A, 'alice', 1).map((m) => ({ ...m, attachments: [file('archive-1')] })),
      { backfill: false, merge: (_, incoming) => incoming },
    );

    await service(h).start();

    expect(await h.repository.get(messageId('alice', 1))).toMatchObject({
      historyCursor: 'archive-2:1',
      attachments: [{ id: 'history:archive-2:1:attachment:0' }],
    });
  });

  it('lists the messages sent while unlinked after the older ones', async () => {
    const h = await relinked(6);
    const order = await h.repository.page(CONV_A, { limit: 10 });
    expect(order.map((m) => m.sentAt)).toEqual([1, 2, 3, 4, 5, 6]);
  });

  it('keeps that order when the gap spans several pages, and hands over what it placed', async () => {
    const h = await relinked(4);
    h.backend.chats.set(CONV_A, again(CONV_A, 13));
    h.storage.removeItem(`${HISTORY_IMPORT_KEY_PREFIX}:${SCOPE}`);
    const changed: number[] = [];
    await service(h, {
      onStoredChanged: (_, placed) => {
        changed.push(...placed.map((m) => m.sentAt));
      },
    }).start();
    const order = await h.repository.page(CONV_A, { limit: 20 });
    expect(order.map((m) => m.sentAt)).toEqual(Array.from({ length: 13 }, (_, i) => i + 1));
    expect(changed.sort((a, b) => a - b)).toEqual(Array.from({ length: 9 }, (_, i) => i + 5));
  });
});
