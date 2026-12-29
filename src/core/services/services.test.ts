import { describe, expect, it, vi } from 'vitest';
import { MockBackend } from '@/core/backend/mock';
import {
  MAX_ATTACHMENT_BYTES,
  MENTION_PLACEHOLDER,
  applyDelete,
  applyReaction,
  canEditMessage,
  directConversationId,
  messageId,
  pendingMessageId,
  type ConversationId,
  type Message,
} from '@/core/domain';
import { AppError, ManualScheduler } from '@/core/lib';
import { createMemoryStorage, MemoryMessageRepository } from '@/core/persistence';
import {
  createStores,
  localSelectors,
  messagesSelectors,
  TYPING_TTL_MS,
  typingSelectors,
  type Stores,
} from '@/core/stores';
import { emojiImageKey } from '@/core/stores/customEmoji';
import { HistoryService } from './HistoryService';
import { PendingOpsBuffer } from './PendingOpsBuffer';
import { PostConnect } from './PostConnect';
import { ReactionWatch } from './ReactionWatch';
import { ReceiptBuffer } from './ReceiptBuffer';
import { ATTACHMENTS_LOST_ERROR, SendService } from './SendService';
import { SentMarkers } from './sentMarkers';
import { SyncService, wasConnectionErrorReported } from './SyncService';
import type { DraftPipeline, OutgoingDraft } from './types';

const NOW = Date.UTC(2026, 8, 30, 15, 30);
const flush = () => new Promise<void>((r) => setTimeout(r, 0));

interface SetupOptions {
  latencyMs?: number;
  pipeline?: DraftPipeline;
  start?: boolean;
  repository?: MemoryMessageRepository;
  stores?: Stores;
  noServerHistory?: boolean;
  maxOpenConversations?: number;
  sentMarkers?: SentMarkers;
  reactionWatch?: ReactionWatch;
}

async function setup(options: SetupOptions = {}) {
  const scheduler = new ManualScheduler(NOW);
  const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
  if (options.noServerHistory) backend.capabilities.setFeature('history', false);
  const repository = options.repository ?? new MemoryMessageRepository();
  const stores = options.stores ?? createStores();
  const onError = vi.fn();
  const receipts = new ReceiptBuffer();
  const sync = new SyncService({
    backend,
    repository,
    stores,
    clock: scheduler,
    scheduler,
    receipts,
    ...(options.reactionWatch ? { reactionWatch: options.reactionWatch } : {}),
    onError,
  });
  if (options.start !== false) await sync.start();
  if (options.latencyMs) Object.assign(backend, { latencyMs: options.latencyMs });
  let n = 0;
  const send = new SendService({
    backend,
    repository,
    stores,
    clock: scheduler,
    receipts,
    ...(options.reactionWatch ? { reactionWatch: options.reactionWatch } : {}),
    onError,
    newNonce: () => `nonce-${++n}`,
    ...(options.sentMarkers ? { sentMarkers: options.sentMarkers } : {}),
    ...(options.pipeline ? { pipeline: options.pipeline } : {}),
  });
  const history = new HistoryService({
    backend,
    repository,
    stores,
    pageSize: 20,
    onError,
    ...(options.maxOpenConversations !== undefined
      ? { maxOpenConversations: options.maxOpenConversations }
      : {}),
  });
  const conv = (key: string) => backend.world.conversationIds.get(key)!;
  const selfId = backend.world.self.id;
  const memberOf = (id: ConversationId) =>
    backend.world.conversations.get(id)!.memberIds.find((m) => m !== selfId)!;
  const list = (id: ConversationId) => messagesSelectors.list(id)(stores.messages.getState());
  return {
    scheduler,
    backend,
    repository,
    stores,
    sync,
    send,
    history,
    onError,
    conv,
    selfId,
    memberOf,
    list,
  };
}

const incoming = (
  conversationId: ConversationId,
  authorId: string,
  sentAt: number,
  extra: Partial<Message> = {},
): Message => ({
  id: messageId(authorId, sentAt),
  conversationId,
  authorId,
  sentAt,
  receivedAt: NOW,
  body: 'hello',
  ranges: [],
  attachments: [],
  reactions: [],
  status: 'read',
  kind: 'normal',
  ...extra,
});

const draft = (
  conversationId: ConversationId,
  text: string,
  extra: Partial<OutgoingDraft> = {},
): OutgoingDraft => ({
  conversationId,
  text,
  mentionIds: [],
  attachments: [],
  ...extra,
});

describe('SyncService: initial sync', () => {
  it('recovers acknowledged history deadlines after a crash without starting unread timers', async () => {
    const { backend, repository, sync, conv, memberOf } = await setup({
      start: false,
      noServerHistory: true,
    });
    const id = conv('crux');
    const messages = [1, 2, 3].map((sentAt) =>
      incoming(id, memberOf(id), sentAt, {
        historyCursor: `snapshot:${sentAt}`,
        expiresAfterReadMs: 5000,
      }),
    );
    await repository.upsertMany(messages, { backfill: false, merge: (existing) => existing });
    const alreadyExpired = incoming(id, memberOf(id), 4, { expiresAt: NOW - 1 });
    await repository.upsertMany([alreadyExpired], {
      backfill: false,
      merge: (existing) => existing,
    });
    const readHistory = vi.fn();
    const getHistoryReadState = vi.fn().mockResolvedValue([
      { id: messages[0]!.id, unavailable: true },
      { id: messages[1]!.id, expiresAt: NOW + 1000, unavailable: false },
      { id: messages[2]!.id, unavailable: false },
    ]);
    Object.assign(backend, { readHistory, getHistoryReadState });
    backend.capabilities.setFeature('historyArchive', true);
    await sync.start();
    expect(readHistory).not.toHaveBeenCalled();
    expect(getHistoryReadState).toHaveBeenCalledTimes(1);
    expect(await repository.get(messages[0]!.id)).toBeUndefined();
    expect(await repository.get(alreadyExpired.id)).toBeUndefined();
    expect(await repository.get(messages[1]!.id)).toMatchObject({ expiresAt: NOW + 1000 });
    expect(await repository.get(messages[1]!.id)).not.toHaveProperty('expiresAfterReadMs');
    expect(await repository.get(messages[2]!.id)).toMatchObject({ expiresAfterReadMs: 5000 });
    expect(await repository.get(messages[2]!.id)).not.toHaveProperty('expiresAt');
  });

  it('does not store history seeded for a request deleted while it was being fetched', async () => {
    const { backend, stores, repository, sync, conv } = await setup({ start: false });
    const id = conv('crux');
    const fetchHistory = backend.fetchHistory.bind(backend);
    vi.spyOn(backend, 'fetchHistory').mockImplementation(async (target, query) => {
      const page = await fetchHistory(target, query);
      if (target === id) stores.local.getState().markDeleted(id, NOW);
      return page;
    });
    await sync.start();
    expect(await repository.count(id)).toBe(0);
  });

  it('fills stores and repository', async () => {
    const { stores, backend, repository, conv } = await setup();
    expect(stores.session.getState()).toMatchObject({
      link: 'online',
      phase: 'ready',
      backendKind: 'mock',
    });
    expect(stores.session.getState().self?.id).toBe(backend.world.self.id);
    expect(Object.keys(stores.contacts.getState().byId)).toHaveLength(30);
    expect(Object.keys(stores.conversations.getState().byId)).toHaveLength(24);
    expect(await repository.count(conv('orchard-eng'))).toBeGreaterThan(0);
    expect(stores.conversations.getState().unread[conv('orchard-eng')]?.count).toBe(4);
    expect(stores.conversations.getState().unread[conv('orchard-design')]?.count ?? 0).toBe(0);
  });

  it('seeds the phone archived flag for a conversation with no local state yet', async () => {
    const { stores, conv } = await setup();
    // dm-tavi is the mock world's one `historyArchived: true` conversation
    // (content/conversations.ts) — a fresh install has no local state for it.
    expect(localSelectors.conversation(conv('dm-tavi'))(stores.local.getState())).toMatchObject({
      archived: true,
    });
  });

  it('never overrides local state already set for a conversation archived on the phone', async () => {
    const stores = createStores();
    const { backend, sync } = await setup({ stores, start: false });
    const tavi = backend.world.conversationIds.get('dm-tavi')!;
    stores.local.getState().setArchived(tavi, false); // the user already un-archived it in Snowdrop
    await sync.start();
    expect(localSelectors.conversation(tavi)(stores.local.getState())).toMatchObject({
      archived: false,
    });
  });

  it('drops an empty direct conversation, unless its messages are only in history or it is open', async () => {
    const stores = createStores();
    const { backend, sync } = await setup({ stores, start: false, noServerHistory: true });
    const selfId = backend.world.self.id;
    const empty = (peer: string, extra: object = {}) => ({
      id: directConversationId(peer),
      kind: 'direct' as const,
      title: peer,
      memberIds: [selfId, peer],
      adminIds: [],
      expireTimerSec: 0,
      lastActivityAt: 0,
      ...extra,
    });
    const list = backend.listConversations.bind(backend);
    backend.listConversations = async () => [
      ...(await list()),
      empty('stale-peer'),
      empty('history-only', { historyHasMessages: true }),
      empty('opened'),
    ];
    stores.ui.getState().selectConversation(directConversationId('opened'), 'home');
    await sync.start();
    const byId = stores.conversations.getState().byId;
    expect(byId[directConversationId('stale-peer')]).toBeUndefined();
    expect(byId[directConversationId('history-only')]).toBeDefined();
    expect(byId[directConversationId('opened')]).toBeDefined();
  });

  it('(A) buffers events until the initial sync is done, so offline messages count as unread', async () => {
    const scheduler = new ManualScheduler(NOW);
    const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler });
    backend.capabilities.setFeature('history', false); // like signal-cli: no server history
    const stores = createStores();
    const sync = new SyncService({
      backend,
      repository: new MemoryMessageRepository(),
      stores,
      clock: scheduler,
      scheduler,
      onError: vi.fn(),
    });
    const group = backend.world.conversationIds.get('books')!;
    const other = backend.world.conversations.get(group)!.memberIds[1]!;
    const connect = backend.connect.bind(backend);
    // The daemon flushes queued envelopes right after connecting.
    backend.connect = async () => {
      await connect();
      backend.deliver(incoming(group, other, NOW + 5000, { body: 'sent while you were away' }));
    };
    await sync.start();
    await sync.idle();
    expect(stores.conversations.getState().unread[group]).toEqual({ count: 1, mentions: 0 });
  });

  it('(L) restarts cleanly after a failed start without double subscriptions', async () => {
    const s = await setup({ start: false });
    const connect = s.backend.connect.bind(s.backend);
    let fail = true;
    s.backend.connect = async () => {
      if (fail) {
        fail = false;
        throw new Error('down');
      }
      return connect();
    };
    await expect(s.sync.start()).rejects.toThrow('down');
    expect(s.stores.session.getState()).toMatchObject({
      link: 'error',
      phase: 'failed',
    });
    expect(s.stores.session.getState().error?.message).toBe('down');
    await s.sync.start();
    // start() is idempotent while running, too.
    await s.sync.start();
    s.stores.ui.getState().setWindowFocused(false);
    const group = s.conv('books');
    const before = s.stores.conversations.getState().unread[group]?.count ?? 0;
    s.backend.emit('message', incoming(group, s.memberOf(group), NOW + 99_999));
    await s.sync.idle();
    expect(s.stores.conversations.getState().unread[group]?.count).toBe(before + 1);
  });

  it('can stop and start again', async () => {
    const s = await setup();
    await s.sync.stop();
    expect(s.stores.session.getState()).toMatchObject({ link: 'offline', phase: 'idle' });
    await s.sync.start();
    const group = s.conv('books');
    const before = s.stores.conversations.getState().unread[group]?.count ?? 0;
    s.backend.emit('message', incoming(group, s.memberOf(group), NOW + 1));
    await s.sync.idle();
    expect(s.stores.conversations.getState().unread[group]?.count).toBe(before + 1);
  });
});

describe('SyncService: reconnecting', () => {
  /** Counts `connect` calls on the real mock backend. */
  function countConnects(backend: MockBackend) {
    const connect = backend.connect.bind(backend);
    const spy = vi.fn(connect);
    backend.connect = spy;
    return spy;
  }

  it('start() while healthy does not reconnect', async () => {
    const s = await setup();
    const connect = countConnects(s.backend);
    await s.sync.start();
    expect(connect).not.toHaveBeenCalled();
  });

  it.each(['error', 'offline'] as const)(
    'a Retry after a successful start that later dropped (%s) reconnects the backend',
    async (status) => {
      const s = await setup();
      const connect = countConnects(s.backend);
      s.stores.session.getState().setLink(status);
      await s.sync.start();
      expect(connect).toHaveBeenCalledTimes(1);
      expect(s.stores.session.getState()).toMatchObject({ link: 'online', phase: 'ready' });
      // Still subscribed exactly once: one arrival, one unread.
      s.stores.ui.getState().setWindowFocused(false);
      const group = s.conv('books');
      const before = s.stores.conversations.getState().unread[group]?.count ?? 0;
      s.backend.emit('message', incoming(group, s.memberOf(group), NOW + 77_777));
      await s.sync.idle();
      expect(s.stores.conversations.getState().unread[group]?.count).toBe(before + 1);
    },
  );

  it('a failed reconnect reports the error, and the next Retry tries again', async () => {
    const s = await setup();
    const connect = s.backend.connect.bind(s.backend);
    let fail = true;
    const spy = vi.fn(async () => {
      if (fail) throw new Error('still down');
      return connect();
    });
    s.backend.connect = spy;
    s.stores.session.getState().setLink('error');
    await expect(s.sync.start()).rejects.toThrow('still down');
    expect(s.stores.session.getState()).toMatchObject({
      link: 'error',
      phase: 'degraded',
    });
    expect(s.stores.session.getState().error?.message).toBe('still down');
    fail = false;
    await s.sync.start();
    expect(spy).toHaveBeenCalledTimes(2);
    expect(s.stores.session.getState()).toMatchObject({ link: 'online', error: null });
  });

  it('a Retry while a connect is in flight joins it', async () => {
    const s = await setup({ start: false });
    const connect = countConnects(s.backend);
    const first = s.sync.start();
    const second = s.sync.start();
    await Promise.all([first, second]);
    expect(connect).toHaveBeenCalledTimes(1);
    // Same while reconnecting.
    s.stores.session.getState().setLink('error');
    const third = s.sync.start();
    const fourth = s.sync.start();
    await Promise.all([third, fourth]);
    expect(connect).toHaveBeenCalledTimes(2);
  });
});

describe('SyncService: post-connect steps', () => {
  function build() {
    const scheduler = new ManualScheduler(NOW);
    const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
    const postConnect = new PostConnect(vi.fn());
    const sync = new SyncService({
      backend,
      repository: new MemoryMessageRepository(),
      stores: createStores(),
      clock: scheduler,
      scheduler,
      postConnect,
    });
    return { scheduler, sync, postConnect };
  }

  it('start() resolves once the session is ready, not when the after-ready steps are done', async () => {
    const { sync, postConnect } = build();
    let release: () => void = () => undefined;
    postConnect.add(
      'after-ready',
      'slow',
      () =>
        new Promise<void>((resolve) => {
          release = resolve;
        }),
    );
    await sync.start();
    let settled = false;
    void sync.settled().then(() => {
      settled = true;
    });
    await flush();
    expect(settled).toBe(false);
    release();
    await sync.settled();
    expect(settled).toBe(true);
  });

  it('stop() does not wait on a step that hangs', async () => {
    const { sync, postConnect, scheduler } = build();
    postConnect.add('after-ready', 'hung', () => new Promise<void>(() => undefined));
    await sync.start();
    const stopping = sync.stop();
    await flush();
    scheduler.advance(5_000);
    await expect(stopping).resolves.toBeUndefined();
  });

  it('runs the steps again after a stop() and a new start()', async () => {
    const { sync, postConnect } = build();
    const step = vi.fn();
    const early = vi.fn();
    postConnect.add('before-live', 'early', early);
    postConnect.add('after-ready', 'step', step);
    await sync.start();
    await sync.settled();
    await sync.stop();
    await sync.start();
    await sync.settled();
    expect(early).toHaveBeenCalledTimes(2);
    expect(step).toHaveBeenCalledTimes(2);
  });
});

describe('SyncService: events', () => {
  it('counts incoming messages and mentions for background conversations', async () => {
    const { stores, backend, sync, conv, selfId, memberOf, history, list } = await setup();
    const id = conv('orchard-design');
    await history.open(id);
    backend.deliver(incoming(id, memberOf(id), NOW + 1));
    backend.deliver(
      incoming(id, memberOf(id), NOW + 2, {
        body: MENTION_PLACEHOLDER,
        ranges: [{ start: 0, length: 1, mentionId: selfId }],
      }),
    );
    await sync.idle();
    expect(stores.conversations.getState().unread[id]).toEqual({ count: 2, mentions: 1 });
    expect(
      list(id)
        .slice(-2)
        .map((m) => m.sentAt),
    ).toEqual([NOW + 1, NOW + 2]);
  });

  it('(D) ignores duplicate deliveries for unread, and keeps later edits/reactions', async () => {
    const { stores, backend, sync, repository, conv, memberOf } = await setup();
    const id = conv('books');
    const author = memberOf(id);
    const before = stores.conversations.getState().unread[id]?.count ?? 0;
    const m = incoming(id, author, NOW + 1000);
    const onMessage = vi.fn();
    sync.on('message', onMessage);
    backend.emit('message', m);
    backend.emit('reaction', {
      conversationId: id,
      targetAuthorId: author,
      targetSentAt: NOW + 1000,
      reaction: { emoji: '🎯', authorId: author, at: NOW },
      remove: false,
    });
    backend.emit('message', m);
    await sync.idle();
    expect(stores.conversations.getState().unread[id]?.count).toBe(before + 1);
    expect((await repository.get(m.id))?.reactions).toHaveLength(1);
    expect(onMessage).toHaveBeenCalledOnce();
  });

  it('keeps a reaction only when it is a single emoji, whichever backend delivered it', async () => {
    const { backend, sync, repository, conv, memberOf } = await setup();
    const id = conv('books');
    const author = memberOf(id);
    const m = incoming(id, author, NOW + 1000);
    backend.emit('message', m);
    for (const emoji of ['FREE CRYPTO click here', '👍'.repeat(40), '👍 ok', '']) {
      backend.emit('reaction', {
        conversationId: id,
        targetAuthorId: author,
        targetSentAt: NOW + 1000,
        reaction: { emoji, authorId: author, at: NOW },
        remove: false,
      });
    }
    await sync.idle();
    expect((await repository.get(m.id))?.reactions).toEqual([]);
    backend.emit('reaction', {
      conversationId: id,
      targetAuthorId: author,
      targetSentAt: NOW + 1000,
      reaction: { emoji: '👍', authorId: author, at: NOW },
      remove: false,
    });
    await sync.idle();
    expect((await repository.get(m.id))?.reactions).toHaveLength(1);
  });

  it('(regression) buffers a reaction that arrives before its target message', async () => {
    const { backend, sync, repository, conv, memberOf } = await setup();
    const id = conv('books');
    const author = memberOf(id);
    const m = incoming(id, author, NOW + 1000);
    // Out of order: the reaction lands before the message it targets.
    backend.emit('reaction', {
      conversationId: id,
      targetAuthorId: author,
      targetSentAt: NOW + 1000,
      reaction: { emoji: '🎯', authorId: author, at: NOW },
      remove: false,
    });
    backend.emit('message', m);
    await sync.idle();
    expect((await repository.get(m.id))?.reactions).toHaveLength(1);
  });

  it('(regression) buffers a delete that arrives before its target message', async () => {
    const { backend, sync, repository, conv, memberOf } = await setup();
    const id = conv('books');
    const author = memberOf(id);
    const m = incoming(id, author, NOW + 1000);
    // Out of order: the remote delete lands before the message it targets.
    backend.emit('messageDeleted', {
      conversationId: id,
      authorId: author,
      targetSentAt: NOW + 1000,
    });
    backend.emit('message', m);
    await sync.idle();
    expect((await repository.get(m.id))?.deleted).toBe(true);
  });

  it('(J) counts a message from a sender with a skewed clock', async () => {
    const { stores, backend, sync, conv, memberOf } = await setup();
    stores.ui.getState().setWindowFocused(false);
    const id = conv('books');
    await sync.markConversationRead(id);
    backend.emit(
      'message',
      incoming(id, memberOf(id), NOW - 3_600_000, { body: 'my clock is slow' }),
    );
    await sync.idle();
    expect(stores.conversations.getState().unread[id]?.count).toBe(1);
  });

  it('(K) applies edits in order and ignores stale ones', async () => {
    const { backend, sync, repository, conv, memberOf } = await setup();
    const id = conv('books');
    const author = memberOf(id);
    const m = incoming(id, author, NOW + 1000, { body: 'v0' });
    backend.emit('message', m);
    backend.emit('messageEdited', {
      conversationId: id,
      authorId: author,
      targetSentAt: NOW + 1000,
      body: 'v2',
      ranges: [],
      editedAt: NOW + 3000,
    });
    backend.emit('messageEdited', {
      conversationId: id,
      authorId: author,
      targetSentAt: NOW + 1000,
      body: 'v1',
      ranges: [],
      editedAt: NOW + 2000,
    });
    await sync.idle();
    expect(await repository.get(m.id)).toMatchObject({ body: 'v2', edits: 1 });
  });

  it('drops an edit that reaches the server more than 48 hours after its message', async () => {
    const { backend, sync, repository, conv, memberOf } = await setup();
    const id = conv('books');
    const author = memberOf(id);
    const m = incoming(id, author, NOW + 1000, { body: 'original' });
    backend.emit('message', m);
    const edit = (body: string, editedAt: number, serverAt: number | undefined) => {
      backend.emit('messageEdited', {
        conversationId: id,
        authorId: author,
        targetSentAt: NOW + 1000,
        body,
        ranges: [],
        editedAt,
        ...(serverAt === undefined ? {} : { serverAt }),
      });
    };
    edit('too late', NOW + 2000, NOW + 1000 + 2 * 86_400_000 + 1);
    await sync.idle();
    expect(await repository.get(m.id)).toMatchObject({ body: 'original' });

    // Just inside the window, and one the transport gave no server time for, both apply.
    edit('in time', NOW + 3000, NOW + 1000 + 2 * 86_400_000);
    await sync.idle();
    expect(await repository.get(m.id)).toMatchObject({ body: 'in time', edits: 1 });
    edit('no server time', NOW + 4000, undefined);
    await sync.idle();
    expect(await repository.get(m.id)).toMatchObject({ body: 'no server time', edits: 2 });
  });

  it('applies deletions (with admin attribution) and un-counts them', async () => {
    const { stores, backend, sync, repository, conv, memberOf } = await setup();
    const id = conv('books');
    const author = memberOf(id);
    const m = incoming(id, author, NOW + 10);
    backend.deliver(m);
    await sync.idle();
    const before = stores.conversations.getState().unread[id]!.count;
    backend.emit('messageDeleted', {
      conversationId: id,
      authorId: author,
      targetSentAt: NOW + 10,
      deletedBy: 'admin-x',
    });
    await sync.idle();
    expect(await repository.get(m.id)).toMatchObject({ deleted: true, deletedBy: 'admin-x' });
    expect(stores.conversations.getState().unread[id]!.count).toBe(before - 1);
  });

  it('ignores a reaction or a pin that arrives after the message was deleted for everyone', async () => {
    const { backend, sync, repository, conv, memberOf } = await setup();
    const id = conv('books');
    const author = memberOf(id);
    const m = incoming(id, author, NOW + 10);
    backend.deliver(m);
    await sync.idle();
    backend.emit('messageDeleted', {
      conversationId: id,
      authorId: author,
      targetSentAt: NOW + 10,
    });
    await sync.idle();
    backend.emit('reaction', {
      conversationId: id,
      targetAuthorId: author,
      targetSentAt: NOW + 10,
      reaction: { emoji: '🎯', authorId: author, at: NOW },
      remove: false,
    });
    backend.emit('messagePinned', {
      conversationId: id,
      targetAuthorId: author,
      targetSentAt: NOW + 10,
      pinned: true,
      by: author,
      at: NOW + 20,
    });
    await sync.idle();
    const stored = await repository.get(m.id);
    expect(stored?.deleted).toBe(true);
    expect(stored?.reactions).toEqual([]);
    expect(stored?.pinned).toBeUndefined();
  });

  it('applies pin events', async () => {
    const { backend, sync, repository, conv, memberOf } = await setup();
    const id = conv('books');
    const author = memberOf(id);
    backend.deliver(incoming(id, author, NOW + 10));
    const pin = {
      conversationId: id,
      targetAuthorId: author,
      targetSentAt: NOW + 10,
      by: author,
      at: NOW + 20,
    };
    backend.emit('messagePinned', { ...pin, pinned: true });
    await sync.idle();
    expect((await repository.get(messageId(author, NOW + 10)))?.pinned).toBe(true);
    backend.emit('messagePinned', { ...pin, pinned: false });
    await sync.idle();
    expect((await repository.get(messageId(author, NOW + 10)))?.pinned).toBeUndefined();
  });

  it('auto-marks read (with receipts) when the conversation is being viewed', async () => {
    const { stores, backend, sync, conv, memberOf } = await setup();
    const id = conv('orchard-eng');
    const markRead = vi.spyOn(backend, 'markRead');
    stores.ui.getState().selectConversation(id);
    backend.deliver(incoming(id, memberOf(id), NOW + 5));
    await sync.idle();
    expect(stores.conversations.getState().unread[id]?.count).toBe(0);
    // The 4 pre-existing unread + the new one are acknowledged together.
    expect(markRead.mock.calls[0]?.[1]).toHaveLength(5);
  });

  it('does not auto-read a chat the user marked unread, while it is open', async () => {
    const { stores, backend, sync, conv, memberOf } = await setup();
    const id = conv('orchard-eng');
    const markRead = vi.spyOn(backend, 'markRead');
    stores.ui.getState().selectConversation(id);
    stores.local.getState().setMarkedUnread(id, true);
    backend.deliver(incoming(id, memberOf(id), NOW + 5));
    await sync.idle();
    expect(stores.local.getState().conversations[id]?.markedUnread).toBe(true);
    expect(stores.conversations.getState().unread[id]?.count).toBe(5);
    expect(markRead).not.toHaveBeenCalled();
    // Reading it (the user's own act) ends the hold.
    await sync.markConversationRead(id);
    expect(stores.local.getState().conversations[id]?.markedUnread).toBeUndefined();
  });

  it('skips read receipts when disabled', async () => {
    const { stores, backend, sync, conv } = await setup();
    stores.settings.getState().update('behaviour', { sendReadReceipts: false });
    const markRead = vi.spyOn(backend, 'markRead');
    await sync.markConversationRead(conv('crux'));
    // No receipt to the senders, but the user's other devices still hear about the read.
    expect(markRead).toHaveBeenCalledTimes(1);
    expect(markRead.mock.calls[0]?.[2]).toEqual({ syncOnly: true });
    expect(stores.conversations.getState().unread[conv('crux')]?.count).toBe(0);
  });

  it('isolates a failing handler so later events still apply', async () => {
    const { backend, sync, repository, conv, onError } = await setup();
    const id = conv('books');
    vi.spyOn(repository, 'update').mockRejectedValueOnce(new Error('disk full'));
    backend.emit('messageEdited', {
      conversationId: id,
      authorId: 'x',
      targetSentAt: 1,
      body: '',
      ranges: [],
      editedAt: 2,
    });
    backend.deliver(incoming(id, 'someone', NOW + 20));
    await sync.idle();
    expect(onError).toHaveBeenCalledWith(expect.any(Error), 'sync: messageEdited handler failed');
    expect(await repository.get(messageId('someone', NOW + 20))).toBeDefined();
  });

  it('expires typing indicators and clears them when the author’s message lands', async () => {
    const { stores, backend, sync, scheduler, conv } = await setup();
    const id = conv('crux');
    backend.emit('typing', { conversationId: id, authorId: 'a', typing: true });
    expect(typingSelectors.typers(id)(stores.typing.getState())).toEqual(['a']);
    scheduler.advance(TYPING_TTL_MS);
    expect(typingSelectors.typers(id)(stores.typing.getState())).toEqual([]);
    backend.emit('typing', { conversationId: id, authorId: 'b', typing: true });
    backend.deliver(incoming(id, 'b', NOW + 1));
    await sync.idle();
    expect(typingSelectors.typers(id)(stores.typing.getState())).toEqual([]);
  });

  it('applies read sync from another device', async () => {
    const { stores, backend, sync, repository, conv, selfId } = await setup();
    const id = conv('crux');
    const unread = await repository.listAfter(id, stores.conversations.getState().readCursors[id]!);
    const others = unread.filter((m) => m.authorId !== selfId);
    const third = others[2]!;
    backend.emit('readSync', { messages: [{ authorId: third.authorId, sentAt: third.sentAt }] });
    await sync.idle();
    expect(stores.conversations.getState().unread[id]?.count).toBe(others.length - 3);
  });

  it('(E) keeps local state when the backend updates a conversation', async () => {
    const { stores, backend, sync, conv } = await setup();
    const id = conv('books');
    stores.local
      .getState()
      .patchConversation(id, { pinned: true, muted: true, archived: true, draft: 'wip' });
    backend.emit('conversationUpdated', {
      ...backend.world.conversations.get(id)!,
      title: 'Renamed',
      lastActivityAt: 0,
    });
    await sync.idle();
    expect(stores.conversations.getState().byId[id]?.title).toBe('Renamed');
    expect(localSelectors.conversation(id)(stores.local.getState())).toEqual({
      pinned: true,
      muted: true,
      archived: true,
      draft: 'wip',
    });
  });

  it('synthesises a DM for an unknown sender and coalesces conversation refreshes', async () => {
    const { stores, backend, sync } = await setup();
    const list = vi.spyOn(backend, 'listConversations');
    const stranger = 'b0c1d2e3-0000-4000-8000-000000000001';
    const dm = directConversationId(stranger);
    backend.emit('message', incoming(dm, stranger, NOW + 1, { body: 'hi, new here' }));
    backend.emit('message', incoming(dm, stranger, NOW + 2, { body: 'again' }));
    await sync.idle();
    await flush();
    expect(stores.conversations.getState().byId[dm]).toMatchObject({
      kind: 'direct',
      memberIds: [backend.world.self.id, stranger],
    });
    expect(stores.conversations.getState().unread[dm]?.count).toBe(2);
    // Two unknown-conversation messages → at most one refresh plus one follow-up.
    expect(list.mock.calls.length).toBeLessThanOrEqual(2);
  });

  it('a new message brings an archived chat back to the list, pinned or muted or not; read state and system lines do not', async () => {
    const { stores, backend, sync, conv, memberOf } = await setup();
    const id = conv('crux-trips');
    const other = conv('books');
    stores.local.getState().setMuted(id, true);
    stores.local.getState().setArchived(id, true);
    stores.local.getState().setArchived(other, true);
    backend.deliver(
      incoming(other, memberOf(other), NOW + 1, { kind: 'system', systemText: 'timer changed' }),
    );
    await sync.idle();
    expect(stores.local.getState().conversations[other]?.archived).toBe(true);
    backend.deliver(incoming(id, memberOf(id), NOW + 2));
    await sync.idle();
    expect(stores.local.getState().conversations[id]).toMatchObject({
      archived: false,
      muted: true,
    });
    expect(stores.local.getState().conversations[other]?.archived).toBe(true);
  });

  it('purges expired disappearing messages', async () => {
    const { backend, sync, scheduler, repository, conv, memberOf, history, list } = await setup();
    const id = conv('crux-trips');
    await history.open(id);
    const m = incoming(id, memberOf(id), NOW + 1, { expiresAt: NOW + 5_000 });
    backend.deliver(m);
    await sync.idle();
    expect(list(id).some((x) => x.id === m.id)).toBe(true);
    scheduler.advance(5_000);
    await sync.idle();
    expect(await repository.get(m.id)).toBeUndefined();
    expect(list(id).some((x) => x.id === m.id)).toBe(false);
  });

  it('reports failed initial sync as an error state', async () => {
    const scheduler = new ManualScheduler(NOW);
    const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler });
    vi.spyOn(backend, 'listContacts').mockRejectedValue(new Error('boom'));
    const stores = createStores();
    const sync = new SyncService({
      backend,
      repository: new MemoryMessageRepository(),
      stores,
      clock: scheduler,
      scheduler,
      onError: vi.fn(),
    });
    await expect(sync.start()).rejects.toThrow('boom');
    expect(stores.session.getState()).toMatchObject({
      link: 'error',
      phase: 'failed',
    });
    expect(stores.session.getState().error?.message).toBe('boom');
    // Nothing is catching up once the start has failed.
    expect(stores.session.getState()).toMatchObject({
      catchingUp: false,
      notificationsHeld: false,
    });
  });

  it('logs an expected setup state once, at info, instead of as an error', async () => {
    const scheduler = new ManualScheduler(NOW);
    const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler });
    vi.spyOn(backend, 'connect').mockRejectedValue(
      Object.assign(new Error('signal-cli has no account yet.'), { kind: 'no-account' }),
    );
    const stores = createStores();
    const onError = vi.fn();
    const sync = new SyncService({
      backend,
      repository: new MemoryMessageRepository(),
      stores,
      clock: scheduler,
      scheduler,
      onError,
    });
    const consoleInfo = vi.spyOn(console, 'info').mockImplementation(() => undefined);
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    let caught: unknown;
    await sync.start().catch((e: unknown) => {
      caught = e;
    });

    expect(stores.session.getState()).toMatchObject({
      link: 'error',
      phase: 'needs-link',
    });
    expect(stores.session.getState().error?.kind).toBe('no-account');
    // Not logged as an error at all: an expected first-run state, not a failure.
    expect(onError).not.toHaveBeenCalled();
    expect(consoleError).not.toHaveBeenCalled();
    // Logged exactly once, at info, with a clear message (not the raw exception text).
    // (The catch-up hold's own diagnostics line is a different message.)
    const setupLines = consoleInfo.mock.calls.filter((call) =>
      /no linked account yet/u.test(String(call[0])),
    );
    expect(setupLines).toHaveLength(1);
    // Tagged so other call sites that see the same rejection (App.tsx) skip it.
    expect(wasConnectionErrorReported(caught)).toBe(true);

    consoleInfo.mockRestore();
    consoleError.mockRestore();
  });

  it('retries account-unavailable automatically every 60s, never routing to the link screen', async () => {
    const scheduler = new ManualScheduler(NOW);
    const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler });
    const realConnect = backend.connect.bind(backend);
    let attempts = 0;
    // The first attempt fails transiently; the retry uses the real
    // MockBackend connect (so it emits its own status events like a real
    // success would), to prove the eventual 'online' isn't just asserted
    // past a bypassed mock.
    const connect = vi.spyOn(backend, 'connect').mockImplementation(() => {
      attempts++;
      if (attempts === 1) {
        return Promise.reject(
          Object.assign(new Error("signal-cli couldn't load the linked account."), {
            kind: 'account-unavailable',
          }),
        );
      }
      return realConnect();
    });
    const stores = createStores();
    const onError = vi.fn();
    const sync = new SyncService({
      backend,
      repository: new MemoryMessageRepository(),
      stores,
      clock: scheduler,
      scheduler,
      onError,
    });

    await sync.start().catch(() => undefined);
    expect(connect).toHaveBeenCalledTimes(1);
    expect(stores.session.getState()).toMatchObject({
      link: 'error',
      phase: 'failed',
    });
    expect(stores.session.getState().error?.kind).toBe('account-unavailable');
    // A real failure, not a setup state: logged once, at error.
    expect(onError).toHaveBeenCalledTimes(1);

    // Nothing happens before the 60s mark.
    scheduler.advance(59_000);
    await flush();
    expect(connect).toHaveBeenCalledTimes(1);

    // At 60s, it retries on its own — no manual Retry click needed — and
    // this time connect() succeeds.
    scheduler.advance(1_000);
    await sync.start();
    expect(connect).toHaveBeenCalledTimes(2);
    expect(stores.session.getState()).toMatchObject({ link: 'online', phase: 'ready' });
  });

  it('stops retrying account-unavailable once the service is stopped', async () => {
    const scheduler = new ManualScheduler(NOW);
    const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler });
    const connect = vi.spyOn(backend, 'connect').mockRejectedValue(
      Object.assign(new Error("signal-cli couldn't load the linked account."), {
        kind: 'account-unavailable',
      }),
    );
    const stores = createStores();
    const sync = new SyncService({
      backend,
      repository: new MemoryMessageRepository(),
      stores,
      clock: scheduler,
      scheduler,
      onError: vi.fn(),
    });

    await sync.start().catch(() => undefined);
    expect(connect).toHaveBeenCalledTimes(1);
    await sync.stop();
    scheduler.advance(120_000);
    await flush();
    // The pending retry was cancelled by stop(): no further connect attempts.
    expect(connect).toHaveBeenCalledTimes(1);
  });

  it('logs a real connection failure once, at error, not three times', async () => {
    const scheduler = new ManualScheduler(NOW);
    const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler });
    vi.spyOn(backend, 'connect').mockRejectedValue(new Error('connection refused'));
    const stores = createStores();
    const onError = vi.fn();
    const sync = new SyncService({
      backend,
      repository: new MemoryMessageRepository(),
      stores,
      clock: scheduler,
      scheduler,
      onError,
    });
    let caught: unknown;
    await sync.start().catch((e: unknown) => {
      caught = e;
    });

    // Exactly once: SyncService is the sole logger of this failure (App.tsx
    // and ConnectionBanner, which also see it, must not log it again).
    expect(onError).toHaveBeenCalledTimes(1);
    expect(onError).toHaveBeenCalledWith(expect.any(Error), 'initial sync failed');
    expect(wasConnectionErrorReported(caught)).toBe(true);
  });

  it('emits processed (new) messages after they are stored', async () => {
    const { backend, sync, repository, conv } = await setup();
    const seen: boolean[] = [];
    sync.on('message', (m) => {
      void repository.get(m.id).then((stored) => seen.push(stored?.seq !== undefined));
    });
    backend.deliver(incoming(conv('books'), 'someone', NOW + 1));
    await sync.idle();
    await flush();
    expect(seen).toEqual([true]);
  });
});

describe('SendService', () => {
  it('writing in an archived chat brings it back to the list', async () => {
    const s = await setup();
    const id = s.conv('books');
    s.stores.local.getState().setArchived(id, true);
    await s.send.send(draft(id, 'back again'));
    expect(s.stores.local.getState().conversations[id]?.archived).toBe(false);
  });

  it('shows a pending message in place, then reconciles it with the server identity', async () => {
    const s = await setup({ latencyMs: 100 });
    const id = s.conv('orchard-eng');
    await s.history.open(id);
    const promise = s.send.send(draft(id, 'hello **world**'));
    await flush();
    const pending = s.stores.messages.getState().findByNonce(id, 'nonce-1');
    expect(pending).toMatchObject({
      id: pendingMessageId('nonce-1'),
      status: 'pending',
      body: 'hello world',
    });
    expect(pending?.ranges).toEqual([{ start: 6, length: 5, style: 'bold' }]);
    // Someone else's message arrives while we wait: ours keeps its earlier place.
    s.backend.deliver(incoming(id, s.memberOf(id), NOW + 50));
    await s.sync.idle();

    s.scheduler.advance(100);
    await expect(promise).resolves.toBe('nonce-1');
    const tail = s.list(id).slice(-2);
    expect(tail[0]).toMatchObject({
      id: messageId(s.selfId, NOW + 100),
      status: 'sent',
      nonce: 'nonce-1',
    });
    expect(tail[1]?.sentAt).toBe(NOW + 50);
    expect(await s.repository.get(pendingMessageId('nonce-1'))).toBeUndefined();
    expect(await s.repository.get(tail[0]!.id)).toMatchObject({ body: 'hello world' });
    expect(await s.repository.listOutbox()).toEqual([]);
  });

  it('includes the sender own custom emoji used in the text, when the backend supports delivering them', async () => {
    const s = await setup();
    s.backend.capabilities.setFeature('customEmojiDelivery', true);
    const sendSpy = vi.spyOn(s.backend, 'send');
    s.stores.local
      .getState()
      .saveCustomEmoji({ kind: 'image', name: 'party', dataUrl: 'data:image/png;base64,aGk=' });
    const id = s.conv('orchard-eng');
    await s.send.send(draft(id, 'hi :party: and :unknown:'));
    await flush();
    expect(sendSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        customEmoji: [{ name: 'party', dataUrl: 'data:image/png;base64,aGk=' }],
      }),
    );
  });

  it('keeps the emoji a message was sent with (P14): removing one from the collection later changes nothing on it', async () => {
    const s = await setup();
    const image = 'data:image/png;base64,aGk=';
    const key = await emojiImageKey(image);
    s.stores.local.getState().saveCustomEmoji({ kind: 'image', name: 'party', dataUrl: image });
    const id = s.conv('orchard-eng');
    await s.history.open(id);
    await s.send.send(draft(id, 'hi :party: and :unknown:'));
    await flush();
    const sentOne = s.list(id).at(-1)!;
    expect(sentOne.sentEmoji).toEqual([{ name: 'party', image: key }]);
    expect(await s.repository.get(sentOne.id)).toMatchObject({
      sentEmoji: [{ name: 'party', image: key }],
    });
    expect(await s.repository.readEmojiImage(key)).toBe(image);
    // A message without any is marked as sent with none, whatever the collection gets later.
    await s.send.send(draft(id, 'plain'));
    await flush();
    expect(s.list(id).at(-1)?.sentEmoji).toEqual([]);
    s.stores.local.getState().removeCustomEmoji('party');
    expect(s.list(id).find((m) => m.id === sentOne.id)?.sentEmoji).toEqual([
      { name: 'party', image: key },
    ]);
    // The image outlives the emoji, for the message that uses it.
    expect(await s.repository.readEmojiImage(key)).toBe(image);
    // Editing keeps an emoji the message already had even though it is gone from the collection.
    expect(await s.send.edit(id, sentOne.id, 'hello :party:')).toBe(true);
    expect(s.list(id).find((m) => m.id === sentOne.id)?.sentEmoji).toEqual([
      { name: 'party', image: key },
    ]);
  });

  it('stores one image for any number of messages that use the same emoji (P14)', async () => {
    const s = await setup();
    const image = 'data:image/png;base64,aGk=';
    const key = await emojiImageKey(image);
    s.stores.local.getState().saveCustomEmoji({ kind: 'image', name: 'party', dataUrl: image });
    const put = vi.spyOn(s.repository, 'putEmojiImage');
    const id = s.conv('orchard-eng');
    await s.history.open(id);
    for (const text of [':party: one', ':party: two', 'three :party:']) {
      await s.send.send(draft(id, text));
      await flush();
    }
    const mine = s.list(id).filter((m) => m.sentEmoji?.length);
    expect(mine).toHaveLength(3);
    for (const m of mine) expect(m.sentEmoji).toEqual([{ name: 'party', image: key }]);
    // No message carries the image itself, only its key.
    expect(JSON.stringify(mine)).not.toContain('aGk=');
    expect(put.mock.calls.every(([k]) => k === key)).toBe(true);
    expect(await s.repository.readEmojiImage(key)).toBe(image);
  });

  it('never attaches customEmoji when the backend has not advertised support for it', async () => {
    const s = await setup();
    s.stores.local
      .getState()
      .saveCustomEmoji({ kind: 'image', name: 'party', dataUrl: 'data:image/png;base64,aGk=' });
    const sendSpy = vi.spyOn(s.backend, 'send');
    const id = s.conv('orchard-eng');
    await s.send.send(draft(id, 'hi :party:'));
    await flush();
    expect(sendSpy.mock.calls[0]?.[0]).not.toHaveProperty('customEmoji');
  });

  it('(C) applies a receipt that arrived before the send was acknowledged', async () => {
    const s = await setup({ latencyMs: 100 });
    const id = s.conv('books');
    await s.history.open(id);
    const p = s.send.send(draft(id, 'hi'));
    await flush();
    s.scheduler.advance(99);
    s.backend.emit('receipt', {
      authorId: s.memberOf(id),
      sentAts: [NOW + 100],
      type: 'delivered',
    });
    await s.sync.idle();
    s.scheduler.advance(1);
    await p;
    expect(s.list(id).at(-1)).toMatchObject({ sentAt: NOW + 100, status: 'delivered' });
    expect((await s.repository.get(messageId(s.selfId, NOW + 100)))?.status).toBe('delivered');
  });

  it('(M) merges with a sync echo that beat the acknowledgement, without downgrading status', async () => {
    const s = await setup({ latencyMs: 100 });
    const id = s.conv('books');
    await s.history.open(id);
    const p = s.send.send(draft(id, 'hi'));
    await flush();
    s.scheduler.advance(100);
    s.backend.emit(
      'message',
      incoming(id, s.selfId, NOW + 100, { body: 'hi', status: 'delivered' }),
    );
    await s.sync.idle();
    await p;
    const mine = s.list(id).filter((m) => m.authorId === s.selfId && m.sentAt >= NOW);
    expect(mine.map((m) => [m.id, m.status, m.nonce])).toEqual([
      [messageId(s.selfId, NOW + 100), 'delivered', 'nonce-1'],
    ]);
  });

  it('advances status on receipts', async () => {
    const { stores, send, sync, scheduler, conv, history } = await setup();
    const id = conv('dm-ines');
    await history.open(id);
    await send.send(draft(id, 'ping'));
    scheduler.advance(10_000);
    await sync.idle();
    expect(messagesSelectors.list(id)(stores.messages.getState()).at(-1)?.status).toBe('read');
  });

  it('records a per-recipient receipt (authorId) alongside the row-level status', async () => {
    const s = await setup();
    const id = s.conv('orchard-eng');
    await s.history.open(id);
    const [recipient] = s.backend.world.conversations
      .get(id)!
      .memberIds.filter((m) => m !== s.selfId);
    await s.send.send(draft(id, 'ping'));
    await flush();
    const sent = s.list(id).findLast((m) => m.authorId === s.selfId)!;
    s.backend.emit('receipt', { authorId: recipient!, sentAts: [sent.sentAt], type: 'delivered' });
    await s.sync.idle();
    const row = s.list(id).find((m) => m.id === sent.id)!;
    expect(row.receipts?.[recipient!]).toMatchObject({ status: 'delivered' });
  });

  it('(highest status rule) a group row shows "read" once any one recipient has, even while others are only delivered', async () => {
    const s = await setup();
    const id = s.conv('orchard-eng');
    await s.history.open(id);
    const members = s.backend.world.conversations.get(id)!.memberIds.filter((m) => m !== s.selfId);
    const [first, second] = members;
    await s.send.send(draft(id, 'status check'));
    await flush();
    const sent = s.list(id).findLast((m) => m.authorId === s.selfId)!;
    s.backend.emit('receipt', { authorId: first!, sentAts: [sent.sentAt], type: 'delivered' });
    s.backend.emit('receipt', { authorId: second!, sentAts: [sent.sentAt], type: 'read' });
    await s.sync.idle();
    const row = s.list(id).find((m) => m.id === sent.id)!;
    expect(row.status).toBe('read');
    expect(row.receipts?.[first!]).toMatchObject({ status: 'delivered' });
    expect(row.receipts?.[second!]).toMatchObject({ status: 'read' });
  });

  it('drops an out-of-order "delivered" that arrives behind a recipient already marked "read"', async () => {
    const s = await setup();
    const id = s.conv('orchard-eng');
    await s.history.open(id);
    const [recipient] = s.backend.world.conversations
      .get(id)!
      .memberIds.filter((m) => m !== s.selfId);
    await s.send.send(draft(id, 'order check'));
    await flush();
    const sent = s.list(id).findLast((m) => m.authorId === s.selfId)!;
    s.backend.emit('receipt', { authorId: recipient!, sentAts: [sent.sentAt], type: 'read' });
    s.backend.emit('receipt', { authorId: recipient!, sentAts: [sent.sentAt], type: 'delivered' });
    await s.sync.idle();
    const row = s.list(id).find((m) => m.id === sent.id)!;
    expect(row.status).toBe('read');
    expect(row.receipts?.[recipient!]).toMatchObject({ status: 'read' });
  });

  it('marks failures, retries and discards', async () => {
    const { stores, send, backend, conv, onError, repository, history } = await setup();
    const id = conv('orchard-eng');
    await history.open(id);
    backend.failNext();
    await send.send(draft(id, 'flaky'));
    expect(stores.messages.getState().findByNonce(id, 'nonce-1')?.status).toBe('failed');
    expect(onError).toHaveBeenCalledWith(expect.any(Error), 'send failed');
    expect(await repository.listOutbox()).toHaveLength(1);

    await send.retry(id, 'nonce-1');
    expect(stores.messages.getState().findByNonce(id, 'nonce-1')?.status).toBe('sent');

    backend.failNext();
    await send.send(draft(id, 'doomed'));
    await send.discard(id, 'nonce-2');
    expect(stores.messages.getState().findByNonce(id, 'nonce-2')).toBeUndefined();
    expect(await repository.get(pendingMessageId('nonce-2'))).toBeUndefined();
    expect(await repository.listOutbox()).toEqual([]);
  });

  it('a retry sends the failed message again with its file', async () => {
    const { stores, send, backend, conv, history } = await setup();
    const id = conv('orchard-eng');
    await history.open(id);
    const data = new Blob(['hello']);
    backend.failNext();
    await send.send(
      draft(id, '', {
        attachments: [
          { fileName: 'notes.txt', contentType: 'text/plain', data, previewUrl: 'blob:local' },
        ],
      }),
    );
    const failed = stores.messages.getState().findByNonce(id, 'nonce-1');
    expect(failed?.status).toBe('failed');
    expect(failed?.attachments[0]).toMatchObject({ fileName: 'notes.txt', url: 'blob:local' });
    const sendSpy = vi.spyOn(backend, 'send');
    await send.retry(id, 'nonce-1');
    expect(sendSpy.mock.calls[0]?.[0].attachments?.[0]).toMatchObject({
      fileName: 'notes.txt',
      data,
    });
    expect(stores.messages.getState().findByNonce(id, 'nonce-1')?.status).toBe('sent');
  });

  it('a send that timed out is marked unconfirmed, and a retry clears that', async () => {
    const { stores, send, backend, conv, repository, history } = await setup();
    const id = conv('orchard-eng');
    await history.open(id);
    backend.failNext(Object.assign(new Error('no answer'), { kind: 'timeout' }));
    await send.send(draft(id, 'slow'));
    expect(stores.messages.getState().findByNonce(id, 'nonce-1')).toMatchObject({
      status: 'failed',
      sendUnconfirmed: true,
    });
    expect((await repository.get(pendingMessageId('nonce-1')))?.sendUnconfirmed).toBe(true);

    // A request written whose reply then failed is just as unknown.
    backend.failNext(Object.assign(new Error('garbled'), { requestSent: true }));
    await send.send(draft(id, 'garbled'));
    expect(stores.messages.getState().findByNonce(id, 'nonce-2')?.sendUnconfirmed).toBe(true);
    await send.discard(id, 'nonce-2');

    // An ordinary failure (connection never opened) is not unconfirmed.
    backend.failNext();
    await send.send(draft(id, 'plain'));
    expect(stores.messages.getState().findByNonce(id, 'nonce-3')?.sendUnconfirmed).toBeUndefined();

    await send.retry(id, 'nonce-1');
    const sent = stores.messages.getState().findByNonce(id, 'nonce-1');
    expect(sent?.status).toBe('sent');
    expect(sent?.sendUnconfirmed).toBeUndefined();
  });

  it('marks a send aborted by shutdown as unconfirmed, not as a plain failure', async () => {
    const { stores, send, backend, conv, history } = await setup();
    const id = conv('orchard-eng');
    await history.open(id);
    // The request left and the app stopped waiting: the daemon may have sent it.
    backend.failNext(new AppError('aborted', 'Request aborted', { outcome: 'maybe-sent' }));
    await send.send(draft(id, 'quit mid-send'));
    expect(stores.messages.getState().findByNonce(id, 'nonce-1')).toMatchObject({
      status: 'failed',
      sendUnconfirmed: true,
    });
    // An abort that says nothing about delivery (a reconnect that was replaced) is a plain failure.
    backend.failNext(new AppError('aborted', 'Request aborted', { outcome: 'unknown' }));
    await send.send(draft(id, 'plain abort'));
    expect(stores.messages.getState().findByNonce(id, 'nonce-2')?.sendUnconfirmed).toBeUndefined();
  });

  it('never gives a user-initiated send a signal of its own, so leaving a screen cannot cancel it', async () => {
    const { send, backend, conv, history } = await setup();
    const id = conv('orchard-eng');
    await history.open(id);
    const spy = vi.spyOn(backend, 'send');
    await send.send(draft(id, 'must complete'));
    expect(spy).toHaveBeenCalledTimes(1);
    expect(spy.mock.calls[0]).toHaveLength(1);
  });

  describe('stickers', () => {
    const sticker = { packId: 'aa01', stickerId: 2, emoji: '🙌', url: 'data:image/svg+xml,x' };

    it('shows the sticker at once as a pending message, then reconciles it as a normal message', async () => {
      const s = await setup({ latencyMs: 100 });
      const id = s.conv('orchard-eng');
      await s.history.open(id);
      const promise = s.send.sendSticker({ conversationId: id, sticker });
      await flush();
      expect(s.stores.messages.getState().findByNonce(id, 'nonce-1')).toMatchObject({
        id: pendingMessageId('nonce-1'),
        status: 'pending',
        body: '',
        attachments: [],
        sticker,
      });
      s.scheduler.advance(100);
      await expect(promise).resolves.toBe('nonce-1');
      expect(s.list(id).at(-1)).toMatchObject({
        id: messageId(s.selfId, NOW + 100),
        status: 'sent',
        nonce: 'nonce-1',
        body: '',
        sticker,
      });
      expect(await s.repository.listOutbox()).toEqual([]);
    });

    it('carries the quote of a reply, and nothing else', async () => {
      const s = await setup();
      const id = s.conv('orchard-eng');
      await s.history.open(id);
      const quote = { authorId: s.memberOf(id), sentAt: NOW - 5, text: 'earlier' };
      await s.send.sendSticker({ conversationId: id, sticker, quote });
      const sent = s.list(id).at(-1)!;
      expect(sent.quote).toEqual(quote);
      expect(sent.sticker).toEqual(sticker);
      expect(sent.attachments).toEqual([]);
    });

    it("sends only the picker's fields, never anything extra", async () => {
      const s = await setup();
      const id = s.conv('orchard-eng');
      await s.history.open(id);
      const sendSpy = vi.spyOn(s.backend, 'send');
      await s.send.sendSticker({
        conversationId: id,
        sticker: { ...sticker, backupAttachment: { id: 'x', contentType: 'image/webp' } },
      });
      expect(sendSpy.mock.calls[0]?.[0].sticker).toEqual(sticker);
    });

    it('marks a failed sticker send failed, keeps it in the outbox, and retries it', async () => {
      const s = await setup();
      const id = s.conv('orchard-eng');
      await s.history.open(id);
      s.backend.failNext();
      await s.send.sendSticker({ conversationId: id, sticker });
      expect(s.stores.messages.getState().findByNonce(id, 'nonce-1')).toMatchObject({
        status: 'failed',
        sticker,
      });
      expect(await s.repository.listOutbox()).toMatchObject([
        { nonce: 'nonce-1', input: { sticker } },
      ]);
      await s.send.retry(id, 'nonce-1');
      expect(s.list(id).at(-1)).toMatchObject({ status: 'sent', sticker });
    });

    it('restores a sticker from the outbox after a restart as a failed, retryable message', async () => {
      const repository = new MemoryMessageRepository();
      const first = await setup({ repository });
      const id = first.conv('orchard-eng');
      first.backend.failNext();
      await first.send.sendSticker({ conversationId: id, sticker });
      const second = await setup({ repository });
      await second.send.restoreOutbox();
      await second.history.open(id);
      expect(second.stores.messages.getState().findByNonce(id, 'nonce-1')).toMatchObject({
        status: 'failed',
        sticker,
      });
      await second.send.retry(id, 'nonce-1');
      expect(second.list(id).at(-1)).toMatchObject({ status: 'sent', sticker });
    });
  });

  it('(10) restores the outbox after a restart as failed, retryable messages', async () => {
    const repository = new MemoryMessageRepository();
    const first = await setup({ repository });
    const id = first.conv('orchard-eng');
    first.backend.failNext();
    await first.send.send(draft(id, 'written before the crash'));

    // "Reload": fresh stores and services over the same repository.
    const second = await setup({ repository });
    expect(await second.send.restoreOutbox()).toBe(1);
    await second.history.open(id);
    expect(second.stores.messages.getState().findByNonce(id, 'nonce-1')).toMatchObject({
      status: 'failed',
      body: 'written before the crash',
    });
    await second.send.retry(id, 'nonce-1');
    expect(second.list(id).at(-1)).toMatchObject({
      status: 'sent',
      body: 'written before the crash',
    });
  });

  describe('a storage failure after the backend acknowledged a send', () => {
    it('retries the commit, so a transient failure leaves a normal sent message', async () => {
      const s = await setup();
      const id = s.conv('orchard-eng');
      await s.history.open(id);
      const backendSend = vi.spyOn(s.backend, 'send');
      vi.spyOn(s.repository, 'commitOutgoing').mockRejectedValueOnce(new Error('quota'));
      await s.send.send(draft(id, 'goes through'));
      expect(backendSend).toHaveBeenCalledTimes(1);
      expect(s.list(id).at(-1)).toMatchObject({ status: 'sent', body: 'goes through' });
      expect(await s.repository.listOutbox()).toEqual([]);
      expect(s.onError).not.toHaveBeenCalled();
    });

    it('is shown as sent, never offered for resend, and is completed on the next start', async () => {
      const repository = new MemoryMessageRepository();
      const first = await setup({ repository });
      const id = first.conv('orchard-eng');
      await first.history.open(id);
      const backendSend = vi.spyOn(first.backend, 'send');
      const commit = vi
        .spyOn(repository, 'commitOutgoing')
        .mockRejectedValue(new Error('disk full'));
      await expect(first.send.send(draft(id, 'went out'))).resolves.toBe('nonce-1');
      expect(backendSend).toHaveBeenCalledTimes(1);
      expect(first.stores.messages.getState().findByNonce(id, 'nonce-1')).toMatchObject({
        status: 'sent',
      });
      expect(first.onError).toHaveBeenCalledOnce();
      // Not stuck: Retry does nothing (it would send a second copy), and a
      // later send still works.
      await first.send.retry(id, 'nonce-1');
      expect(backendSend).toHaveBeenCalledTimes(1);
      commit.mockRestore();

      // Next start: the entry is finished, not failed and not resent.
      const second = await setup({ repository });
      const resend = vi.spyOn(second.backend, 'send');
      await second.send.restoreOutbox();
      expect(resend).not.toHaveBeenCalled();
      expect(await repository.listOutbox()).toEqual([]);
      expect(await repository.get(pendingMessageId('nonce-1'))).toBeUndefined();
      const stored = await repository.page(id, { limit: 50 });
      expect(stored.filter((m) => m.body === 'went out')).toMatchObject([{ status: 'sent' }]);
    });

    it('keeps the message’s expiry when completed after a restart', async () => {
      const repository = new MemoryMessageRepository();
      const first = await setup({ repository });
      const id = first.conv('orchard-eng');
      const conversation = first.stores.conversations.getState().byId[id]!;
      first.stores.conversations.getState().upsertMany([{ ...conversation, expireTimerSec: 3600 }]);
      await first.history.open(id);
      const commit = vi.spyOn(repository, 'commitOutgoing').mockRejectedValue(new Error('full'));
      await first.send.send(draft(id, 'secret'));
      const shown = first.stores.messages.getState().findByNonce(id, 'nonce-1')!;
      expect(shown.expiresAt).toBe(shown.sentAt + 3600_000);
      commit.mockRestore();

      const second = await setup({ repository });
      await second.send.restoreOutbox();
      const stored = (await repository.page(id, { limit: 50 })).find((m) => m.body === 'secret');
      expect(stored?.expiresAt).toBe(shown.expiresAt);
      expect(await repository.expired(shown.expiresAt! + 1, 10)).toHaveLength(1);
    });

    it('is completed after a restart even when the repository could not take the sent state', async () => {
      const repository = new MemoryMessageRepository();
      const storage = createMemoryStorage();
      const markers = () => new SentMarkers(storage, () => 'signal-cli:acct');
      const first = await setup({ repository, sentMarkers: markers() });
      const id = first.conv('orchard-eng');
      await first.history.open(id);
      const backendSend = vi.spyOn(first.backend, 'send');
      vi.spyOn(repository, 'commitOutgoing').mockRejectedValue(new Error('closed'));
      // The repository takes no update either: only the marker survives.
      vi.spyOn(repository, 'update').mockRejectedValue(new Error('closed'));
      await first.send.send(draft(id, 'lost row'));
      expect(backendSend).toHaveBeenCalledTimes(1);
      vi.restoreAllMocks();

      const second = await setup({ repository, sentMarkers: markers() });
      const resend = vi.spyOn(second.backend, 'send');
      await second.send.restoreOutbox();
      expect(resend).not.toHaveBeenCalled();
      const stored = (await repository.page(id, { limit: 50 })).filter(
        (m) => m.body === 'lost row',
      );
      expect(stored).toMatchObject([{ status: 'sent' }]);
      expect(await repository.listOutbox()).toEqual([]);
      // Cleared once completed.
      expect(markers().get('nonce-1')).toBeUndefined();
    });

    it('a sync echo merges into the recorded message, and queued edits are not dropped', async () => {
      const repository = new MemoryMessageRepository();
      const s = await setup({ repository });
      const id = s.conv('orchard-eng');
      await s.history.open(id);
      vi.spyOn(repository, 'commitOutgoing').mockRejectedValue(new Error('full'));
      await s.send.send(draft(id, 'once'));
      const rows = s.list(id).filter((m) => m.body === 'once');
      expect(rows).toHaveLength(1);
      // The row carries its real id, so the phone's copy of it lands on it.
      expect(rows[0]?.id).toBe(messageId(s.selfId, rows[0]!.sentAt));
      s.stores.messages
        .getState()
        .appendLive({ ...rows[0]!, id: messageId(s.selfId, rows[0]!.sentAt) });
      expect(s.list(id).filter((m) => m.body === 'once')).toHaveLength(1);
    });

    it('does not recreate a message in a conversation deleted while its send was in flight', async () => {
      const s = await setup();
      const id = s.conv('orchard-eng');
      await s.history.open(id);
      let land!: (r: { sentAt: number }) => void;
      vi.spyOn(s.backend, 'send').mockImplementation(
        () =>
          new Promise((resolve) => {
            land = resolve;
          }),
      );
      const sending = s.send.send(draft(id, 'too late'));
      await flush();
      s.send.forgetConversation(id);
      await s.repository.deleteConversation(id);
      land({ sentAt: NOW + 5 });
      await sending;
      expect((await s.repository.page(id, { limit: 50 })).some((m) => m.body === 'too late')).toBe(
        false,
      );
      expect(await s.repository.listOutbox()).toEqual([]);
    });

    it('also survives a failure while finishing up (reading the conversation)', async () => {
      const s = await setup();
      const id = s.conv('orchard-eng');
      await s.history.open(id);
      vi.spyOn(s.sync, 'markConversationRead').mockRejectedValue(new Error('boom'));
      const send = new SendService({
        backend: s.backend,
        repository: s.repository,
        stores: s.stores,
        clock: s.scheduler,
        onError: s.onError,
        readConversation: (conversationId) => s.sync.markConversationRead(conversationId),
      });
      await expect(send.send(draft(id, 'fine'))).resolves.toEqual(expect.any(String));
      expect(s.list(id).at(-1)).toMatchObject({ status: 'sent', body: 'fine' });
    });
  });

  it('one outbox entry failing to restore does not stop the others', async () => {
    const repository = new MemoryMessageRepository();
    const first = await setup({ repository });
    const id = first.conv('orchard-eng');
    first.backend.failNext();
    await first.send.send(draft(id, 'one'));
    first.backend.failNext();
    await first.send.send(draft(id, 'two'));

    const second = await setup({ repository });
    vi.spyOn(repository, 'update').mockImplementationOnce(() =>
      Promise.reject(new Error('unreadable')),
    );
    expect(await second.send.restoreOutbox()).toBe(2);
    expect(second.onError).toHaveBeenCalledOnce();
    await second.history.open(id);
    // The other entry was restored.
    expect(second.stores.messages.getState().findByNonce(id, 'nonce-2')).toMatchObject({
      status: 'failed',
    });
  });

  it('(regression) marks a restored message failed with a clear reason when its attachments were lost', async () => {
    const repository = new MemoryMessageRepository();
    const first = await setup({ repository });
    const id = first.conv('orchard-eng');
    // Simulates what IdbMessageRepository.listOutbox returns for a pre-fix
    // outbox row: the attachment bytes are gone, but the entry is flagged
    // rather than silently dropped or resent with junk attachments.
    await repository.stageOutgoing(
      {
        id: pendingMessageId('nonce-lost'),
        conversationId: id,
        authorId: first.selfId,
        sentAt: 1,
        receivedAt: 1,
        seq: await repository.allocateSeq(),
        body: 'photo attached',
        ranges: [],
        attachments: [],
        reactions: [],
        status: 'pending',
        kind: 'normal',
        nonce: 'nonce-lost',
      },
      {
        nonce: 'nonce-lost',
        input: { conversationId: id, body: 'photo attached', ranges: [], attachments: [] },
        createdAt: 1,
        attachmentsLost: true,
      },
    );

    const second = await setup({ repository });
    expect(await second.send.restoreOutbox()).toBe(1);
    await second.history.open(id);
    expect(second.stores.messages.getState().findByNonce(id, 'nonce-lost')).toMatchObject({
      status: 'failed',
      failureReason: ATTACHMENTS_LOST_ERROR,
    });
  });

  it('attaches mentions after markdown parsing and skips empty drafts', async () => {
    const { send, conv, backend, list, history } = await setup();
    const id = conv('orchard-eng');
    await history.open(id);
    const target = backend.world.conversations.get(id)!.memberIds[1]!;
    await send.send(draft(id, `**hey** ${MENTION_PLACEHOLDER} look`, { mentionIds: [target] }));
    const sent = list(id).at(-1)!;
    expect(sent.body).toBe(`hey ${MENTION_PLACEHOLDER} look`);
    expect(sent.ranges).toContainEqual({ start: 4, length: 1, mentionId: target });
    expect(await send.send(draft(id, '   '))).toBeNull();
  });

  it('(3) honours the draft format regardless of the markdown setting', async () => {
    const { stores, send } = await setup();
    stores.settings.getState().update('behaviour', { markdown: false });
    expect(send.compose('**literal**', []).body).toBe('**literal**');
    expect(send.compose('¯\\\\\\_(ツ)\\_/¯', [], 'markdown').body).toBe('¯\\_(ツ)_/¯');
    stores.settings.getState().update('behaviour', { markdown: true });
    expect(send.compose('**x**', [], 'plain').body).toBe('**x**');
  });

  it('runs the draft pipeline', async () => {
    const pipeline: DraftPipeline = {
      transform: (d) => Promise.resolve({ ...d, text: d.text.toUpperCase() }),
      allowsTyping: () => true,
    };
    const { send, conv, list, history } = await setup({ pipeline });
    const id = conv('orchard-eng');
    await history.open(id);
    await send.send(draft(id, 'quiet'));
    expect(list(id).at(-1)?.body).toBe('QUIET');
  });

  it('runs the draft pipeline on an edit too, for the edited text and the backend', async () => {
    const seen: string[] = [];
    const pipeline: DraftPipeline = {
      transform: (d) => {
        seen.push(d.text);
        return Promise.resolve({ ...d, text: d.text.replaceAll('tracked', 'clean') });
      },
      allowsTyping: () => true,
    };
    const { send, backend, conv, list, history } = await setup({ pipeline });
    const id = conv('dm-ines');
    await history.open(id);
    await send.send(draft(id, 'first'));
    const mine = list(id).at(-1)!;
    const edit = vi.spyOn(backend, 'edit');
    expect(await send.edit(id, mine.id, 'first, tracked')).toBe(true);
    expect(seen).toContain('first, tracked');
    expect(edit.mock.calls[0]?.[0].body).toBe('first, clean');
    expect(list(id).at(-1)?.body).toBe('first, clean');
  });

  it("keeps an edit's link preview when a transform cleans its link in the text", async () => {
    const pipeline: DraftPipeline = {
      transform: (d) =>
        Promise.resolve({
          ...d,
          text: d.text.replaceAll('?t=1', ''),
          ...(d.preview
            ? { preview: { ...d.preview, url: d.preview.url.replace('?t=1', '') } }
            : {}),
        }),
      allowsTyping: () => true,
    };
    const { send, backend, conv, list, history } = await setup({ pipeline });
    const id = conv('dm-ines');
    await history.open(id);
    await send.send(draft(id, 'first'));
    const mine = list(id).at(-1)!;
    const edit = vi.spyOn(backend, 'edit');
    const url = 'https://example.org/post?t=1';
    expect(await send.edit(id, mine.id, `see ${url}`, [], { url, title: 'A post' })).toBe(true);
    expect(edit.mock.calls[0]?.[0].body).toBe('see https://example.org/post');
    expect(edit.mock.calls[0]?.[0].preview?.url).toBe('https://example.org/post');
  });

  it('passes the original quote with an edit (signal-cli rebuilds the whole message)', async () => {
    const { send, backend, conv, list, history, memberOf } = await setup();
    const id = conv('dm-ines');
    await history.open(id);
    const quote = { authorId: memberOf(id), sentAt: NOW - 1000, text: 'original' };
    await send.send({ ...draft(id, 'reply'), quote });
    const mine = list(id).at(-1)!;
    const edit = vi.spyOn(backend, 'edit');
    expect(await send.edit(id, mine.id, 'reply, edited')).toBe(true);
    expect(edit.mock.calls[0]?.[0].quote).toEqual(quote);
  });

  describe('edit rules and link previews', () => {
    const URL_ = 'https://example.org/post';
    const sendWithPreview = async (text = `read ${URL_} please`) => {
      const ctx = await setup();
      const id = ctx.conv('dm-ines');
      await ctx.history.open(id);
      await ctx.send.send({
        ...draft(id, text),
        preview: {
          url: URL_,
          title: 'A post',
          description: 'About things',
          image: { contentType: 'image/png', data: new Blob([new Uint8Array([1, 2, 3])]) },
        },
      });
      return { ...ctx, id, mine: ctx.list(id).at(-1)! };
    };

    it('refuses an edit once the 24 hour window has closed, without asking the backend', async () => {
      const { send, backend, scheduler, id, list } = await sendWithPreview('tpyo');
      const mine = list(id).at(-1)!;
      const edit = vi.spyOn(backend, 'edit');
      scheduler.advance(24 * 3_600_000 + 1);
      expect(await send.edit(id, mine.id, 'typo')).toBe(false);
      expect(edit).not.toHaveBeenCalled();
      expect(list(id).at(-1)?.body).toBe('tpyo');
    });

    it('does not send a delete for everyone the recipients would drop (after 24 hours)', async () => {
      const { send, backend, scheduler, id, list } = await sendWithPreview('old news');
      const mine = list(id).at(-1)!;
      const remove = vi.spyOn(backend, 'deleteForEveryone');
      scheduler.advance(24 * 3_600_000 + 1);
      expect(await send.deleteForEveryone(id, mine)).toBe(false);
      expect(remove).not.toHaveBeenCalled();
      expect(list(id).at(-1)?.deleted).toBeUndefined();
    });

    it('refuses an eleventh edit and an edit of a sticker', async () => {
      const { send, scheduler, id, list } = await sendWithPreview('v0');
      const mine = list(id).at(-1)!;
      for (let i = 1; i <= 10; i++) {
        // Edits are ordered by when they were made: each one lands after the last.
        scheduler.advance(1000);
        expect(await send.edit(id, mine.id, `v${i}`)).toBe(true);
      }
      expect(list(id).at(-1)?.edits).toBe(10);
      scheduler.advance(1000);
      expect(await send.edit(id, mine.id, 'v11')).toBe(false);

      await send.sendSticker({ conversationId: id, sticker: { packId: 'p', stickerId: 1 } });
      const sticker = list(id).at(-1)!;
      expect(await send.edit(id, sticker.id, 'caption')).toBe(false);
    });

    it('sends the original preview, image included, again with an edit that keeps its link', async () => {
      const { send, backend, id, mine, list } = await sendWithPreview();
      const edit = vi.spyOn(backend, 'edit');
      expect(await send.edit(id, mine.id, `read ${URL_} now`)).toBe(true);
      const preview = edit.mock.calls[0]?.[0].preview;
      expect(preview).toMatchObject({ url: URL_, title: 'A post', description: 'About things' });
      expect(preview?.image?.contentType).toBe('image/png');
      expect(preview?.image?.data.size).toBe(3);
      expect(list(id).at(-1)?.previews?.[0]).toMatchObject({ url: URL_, title: 'A post' });
    });

    it('still sends the card when the original picture cannot be read', async () => {
      const { send, backend, id, mine } = await sendWithPreview();
      vi.spyOn(backend, 'readAttachmentBlob').mockRejectedValue(new Error('gone'));
      const edit = vi.spyOn(backend, 'edit');
      expect(await send.edit(id, mine.id, `read ${URL_} now`)).toBe(true);
      expect(edit.mock.calls[0]?.[0].preview).toMatchObject({ url: URL_, title: 'A post' });
      expect(edit.mock.calls[0]?.[0].preview?.image).toBeUndefined();
    });

    it('drops the preview, for everyone, when the edit removes its link', async () => {
      const { send, backend, id, mine, list } = await sendWithPreview();
      const edit = vi.spyOn(backend, 'edit');
      expect(await send.edit(id, mine.id, 'never mind the link')).toBe(true);
      expect(edit.mock.calls[0]?.[0].preview).toBeUndefined();
      expect(list(id).at(-1)?.previews).toBeUndefined();
    });

    it('sends a freshly fetched preview for a link the edit added, and none when told to drop it', async () => {
      const { send, backend, scheduler, id, mine, list } = await sendWithPreview();
      const edit = vi.spyOn(backend, 'edit');
      const other = 'https://example.net/other';
      const fresh = { url: other, title: 'Another' };
      expect(await send.edit(id, mine.id, `see ${other}`, [], fresh)).toBe(true);
      expect(edit.mock.calls[0]?.[0].preview).toMatchObject(fresh);
      expect(list(id).at(-1)?.previews?.[0]).toMatchObject({ url: other, title: 'Another' });

      // A preview whose link is not in the text is never sent; `null` drops the original's.
      scheduler.advance(1000);
      expect(await send.edit(id, mine.id, `see ${other} again`, [], null)).toBe(true);
      expect(edit.mock.calls[1]?.[0].preview).toBeUndefined();
      expect(list(id).at(-1)?.previews).toBeUndefined();
    });

    it('restores the original preview when the edit fails', async () => {
      const { send, backend, id, mine, list } = await sendWithPreview();
      backend.failNext();
      expect(await send.edit(id, mine.id, 'no link now')).toBe(false);
      expect(list(id).at(-1)).toMatchObject({ body: mine.body });
      expect(list(id).at(-1)?.previews?.[0]).toMatchObject({ url: URL_ });
    });
  });

  it('shows the local preview of a sent attachment and keeps it when the transport has no URL', async () => {
    const { send, backend, conv, list, history } = await setup();
    const id = conv('dm-ines');
    await history.open(id);
    // A transport that returns attachments without URLs (like signal-cli for large files).
    const real = backend.send.bind(backend);
    vi.spyOn(backend, 'send').mockImplementation(async (input) => {
      const result = await real(input);
      return { ...result, attachments: (result.attachments ?? []).map(({ url: _u, ...a }) => a) };
    });
    const file = new Blob([new Uint8Array(4)], { type: 'image/png' });
    await send.send({
      ...draft(id, ''),
      attachments: [
        {
          fileName: 'a.png',
          contentType: 'image/png',
          data: file,
          previewUrl: 'blob:local-1',
          width: 40,
          height: 20,
        },
      ],
    });
    expect(list(id).at(-1)?.attachments[0]).toMatchObject({
      url: 'blob:local-1',
      width: 40,
      height: 20,
    });
  });

  it('keeps the original of a sent image, and nothing for other files', async () => {
    const { send, repository, conv, list, history } = await setup();
    const id = conv('dm-ines');
    await history.open(id);
    const photo = new Blob([new Uint8Array([1, 2, 3, 4])], { type: 'image/png' });
    const doc = new Blob(['hello'], { type: 'text/plain' });
    await send.send({
      ...draft(id, ''),
      attachments: [
        { fileName: 'a.png', contentType: 'image/png', data: photo },
        { fileName: 'a.txt', contentType: 'text/plain', data: doc },
      ],
    });
    const [image, file] = list(id).at(-1)?.attachments ?? [];
    expect(image).toMatchObject({ original: true });
    expect(file?.original).toBeUndefined();
    const kept = await repository.readSentMedia(image?.id ?? '', 'image/png');
    expect([...new Uint8Array((await kept?.arrayBuffer()) ?? new ArrayBuffer(0))]).toEqual([
      1, 2, 3, 4,
    ]);
    expect(await repository.readSentMedia(file?.id ?? '', 'text/plain')).toBeUndefined();
  });

  it('keeps own small attachments as data URLs in the demo backend', async () => {
    const { send, conv, list, history } = await setup();
    const id = conv('dm-ines');
    await history.open(id);
    const file = new Blob(['hello'], { type: 'text/plain' });
    await send.send({
      ...draft(id, ''),
      attachments: [{ fileName: 'a.txt', contentType: 'text/plain', data: file }],
    });
    expect(list(id).at(-1)?.attachments[0]?.url).toBe('data:text/plain;base64,aGVsbG8=');
  });

  it('refuses an oversize or empty file before staging anything', async () => {
    const { send, conv, list, history, repository } = await setup();
    const id = conv('dm-ines');
    await history.open(id);
    const before = list(id).length;
    const huge = new Blob(['x'], { type: 'text/plain' });
    Object.defineProperty(huge, 'size', { value: MAX_ATTACHMENT_BYTES + 1 });
    await expect(
      send.send({
        ...draft(id, 'here'),
        attachments: [{ fileName: 'big.bin', contentType: 'application/octet-stream', data: huge }],
      }),
    ).rejects.toMatchObject({
      kind: 'user',
      outcome: 'not-sent',
      message: '\u201cbig.bin\u201d is over 100 MB, so it can\u2019t be sent.',
    });
    await expect(
      send.send({
        ...draft(id, ''),
        attachments: [{ fileName: 'none.txt', contentType: 'text/plain', data: new Blob([]) }],
      }),
    ).rejects.toMatchObject({ message: '\u201cnone.txt\u201d is empty.' });
    expect(list(id)).toHaveLength(before);
    expect(await repository.listOutbox()).toEqual([]);
  });

  it('edits optimistically and rolls back on failure', async () => {
    const { send, backend, repository, conv, list, history } = await setup();
    const id = conv('dm-ines');
    await history.open(id);
    await send.send(draft(id, 'tpyo'));
    const mine = list(id).at(-1)!;
    expect(await send.edit(id, mine.id, 'typo')).toBe(true);
    expect(list(id).at(-1)).toMatchObject({ body: 'typo', edits: 1 });
    expect(await repository.get(mine.id)).toMatchObject({ body: 'typo', edits: 1 });

    backend.failNext();
    expect(await send.edit(id, mine.id, 'typo again')).toBe(false);
    expect(list(id).at(-1)).toMatchObject({ body: 'typo', edits: 1 });
    expect(await send.edit(id, mine.id, 'typo')).toBe(false);
  });

  it('(B) queues edit/react/delete on a pending message and replays them on the real id', async () => {
    const s = await setup({ latencyMs: 100 });
    const id = s.conv('books');
    await s.history.open(id);
    const p = s.send.send(draft(id, 'hi'));
    await flush();
    const pending = s.list(id).at(-1)!;
    expect(pending.status).toBe('pending');
    // Pending messages are never the target of "↑ to edit".
    expect(
      messagesSelectors.newestWhere(id, (m) =>
        canEditMessage(m, { selfId: s.selfId, now: pending.sentAt }),
      )(s.stores.messages.getState())?.id,
    ).not.toBe(pending.id);

    expect(await s.send.edit(id, pending.id, 'hi edited')).toBe(true);
    expect(await s.send.react(id, s.list(id).at(-1)!, '👍')).toBe(true);
    // Shown immediately, without waiting for the send.
    expect(s.list(id).at(-1)).toMatchObject({ body: 'hi edited', reactions: [{ emoji: '👍' }] });

    for (let i = 0; i < 4; i++) {
      s.scheduler.advance(100);
      await flush();
    }
    await p;
    const mine = s.list(id).at(-1)!;
    const server = s.backend.world.histories.get(id)!.at(-1)!;
    expect(mine).toMatchObject({ id: messageId(s.selfId, NOW + 100), body: 'hi edited' });
    expect(server).toMatchObject({ sentAt: NOW + 100, body: 'hi edited', edits: 1 });
    expect(server.reactions.map((r) => r.emoji)).toEqual(['👍']);
    expect(await s.repository.get(mine.id)).toMatchObject({
      body: 'hi edited',
      reactions: [{ emoji: '👍' }],
    });
    expect(s.onError).not.toHaveBeenCalled();
  });

  it('(B) editing or deleting a failed (never sent) message changes what will be sent', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    s.backend.failNext();
    await s.send.send(draft(id, 'tpyo'));
    const failed = s.list(id).at(-1)!;
    expect(await s.send.edit(id, failed.id, 'typo')).toBe(true);
    await s.send.retry(id, 'nonce-1');
    expect(s.backend.world.histories.get(id)!.at(-1)).toMatchObject({ body: 'typo' });
    expect(s.backend.world.histories.get(id)!.at(-1)?.edits).toBeUndefined();

    s.backend.failNext();
    await s.send.send(draft(id, 'never mind'));
    expect(await s.send.deleteForEveryone(id, s.list(id).at(-1)!)).toBe(true);
    expect(s.stores.messages.getState().findByNonce(id, 'nonce-2')).toBeUndefined();
  });

  describe('changes queued on a message whose send then fails', () => {
    const untrusted = () =>
      Object.assign(new Error('untrusted'), {
        recipientFailures: [{ recipientId: 'peer', reason: 'untrusted-identity' }],
      });

    /** A send that stays in flight until `fail()` makes it fail (by default the way a changed safety number does). */
    async function sendingUntilFailure(body: string, error: () => Error = untrusted) {
      const onIdentityBlocked = vi.fn();
      const s = await setup();
      const id = s.conv('books');
      await s.history.open(id);
      let fail!: () => void;
      const sendSpy = vi.spyOn(s.backend, 'send').mockImplementationOnce(
        () =>
          new Promise((_resolve, reject) => {
            fail = () => {
              reject(error());
            };
          }),
      );
      const send = new SendService({
        backend: s.backend,
        repository: s.repository,
        stores: s.stores,
        clock: s.scheduler,
        onError: s.onError,
        onIdentityBlocked,
        newNonce: () => 'nonce-q',
      });
      const sending = send.send(draft(id, body));
      await flush();
      return { s, id, send, sending, fail, onIdentityBlocked, sendSpy };
    }

    it('a delete discards the message: no row, no outbox entry, no safety-number prompt', async () => {
      const { s, id, send, sending, fail, onIdentityBlocked } = await sendingUntilFailure('oops');
      expect(await send.deleteForEveryone(id, s.list(id).at(-1)!)).toBe(true);
      fail();
      await sending;
      expect(s.stores.messages.getState().findByNonce(id, 'nonce-q')).toBeUndefined();
      expect(s.list(id).some((m) => m.body === 'oops' || m.deleted)).toBe(false);
      expect(await s.repository.listOutbox()).toEqual([]);
      expect(onIdentityBlocked).not.toHaveBeenCalled();
    });

    it('an edit rewrites what a retry sends, and the failed row shows the new text', async () => {
      const { s, id, send, sending, fail, onIdentityBlocked, sendSpy } =
        await sendingUntilFailure('tpyo');
      expect(await send.edit(id, s.list(id).at(-1)!.id, 'typo')).toBe(true);
      fail();
      await sending;
      const row = s.stores.messages.getState().findByNonce(id, 'nonce-q')!;
      expect(row).toMatchObject({ status: 'failed', body: 'typo' });
      expect(row.editedAt).toBeUndefined();
      expect((await s.repository.listOutbox())[0]?.input).toMatchObject({ body: 'typo' });
      expect(onIdentityBlocked).toHaveBeenCalledTimes(1);
      await send.retry(id, 'nonce-q');
      expect(sendSpy.mock.calls.at(-1)?.[0]).toMatchObject({ body: 'typo' });
      expect(s.backend.world.histories.get(id)!.at(-1)).toMatchObject({ body: 'typo' });
    });

    it('a send that may have gone out keeps what it sent: a queued edit and delete are undone', async () => {
      const { s, id, send, sending, fail } = await sendingUntilFailure('sent?', () =>
        Object.assign(new Error('no answer'), { kind: 'timeout' }),
      );
      const row = () => s.stores.messages.getState().findByNonce(id, 'nonce-q');
      expect(await send.edit(id, row()!.id, 'edited')).toBe(true);
      expect(await send.deleteForEveryone(id, row()!)).toBe(true);
      fail();
      await sending;
      expect(row()).toMatchObject({ status: 'failed', sendUnconfirmed: true, body: 'sent?' });
      expect(row()!.deleted).toBeFalsy();
    });

    it('a reaction is dropped: the failed row carries none', async () => {
      const { s, id, send, sending, fail } = await sendingUntilFailure('react to me');
      expect(await send.react(id, s.list(id).at(-1)!, '👍')).toBe(true);
      expect(s.list(id).at(-1)!.reactions).toHaveLength(1);
      fail();
      await sending;
      const row = s.stores.messages.getState().findByNonce(id, 'nonce-q')!;
      expect(row.status).toBe('failed');
      expect(row.reactions).toEqual([]);
    });
  });

  it('toggles reactions and keeps concurrent reactions on rollback', async () => {
    const { send, backend, sync, conv, selfId, list, history } = await setup();
    const id = conv('dm-ines');
    await history.open(id);
    await send.send(draft(id, 'react to me'));
    const get = () => list(id).at(-1)!;
    await send.toggleReaction(id, get(), '👍');
    expect(get().reactions.map((r) => [r.authorId, r.emoji])).toEqual([[selfId, '👍']]);
    await send.toggleReaction(id, get(), '👍');
    expect(get().reactions).toEqual([]);

    backend.failNext();
    const pending = send.react(id, get(), '🎯');
    backend.emit('reaction', {
      conversationId: id,
      targetAuthorId: selfId,
      targetSentAt: get().sentAt,
      reaction: { emoji: '❤️', authorId: 'peer', at: NOW },
      remove: false,
    });
    expect(await pending).toBe(false);
    await sync.idle();
    expect(get().reactions.map((r) => r.emoji)).toEqual(['❤️']);
  });

  it('deletes own messages for everyone', async () => {
    const { send, conv, list, history } = await setup();
    const id = conv('dm-ines');
    await history.open(id);
    await send.send(draft(id, 'oops'));
    const mine = list(id).at(-1)!;
    expect(await send.deleteForEveryone(id, mine)).toBe(true);
    expect(list(id).at(-1)).toMatchObject({ deleted: true, body: '' });
  });

  it('a failed delete for everyone brings the content back and keeps what changed meanwhile', async () => {
    const { send, backend, stores, conv, list, history } = await setup();
    const id = conv('dm-ines');
    await history.open(id);
    await send.send(draft(id, 'keep me'));
    const mine = list(id).at(-1)!;
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
    vi.spyOn(backend, 'deleteForEveryone').mockImplementation(() => {
      // While the delete is in flight a receipt and a reaction land.
      stores.messages.getState().update(id, mine.id, (m) => ({
        ...m,
        status: 'read',
        reactions: [{ emoji: '👍', authorId: 'peer', at: NOW }],
      }));
      return Promise.reject(new Error('offline'));
    });
    expect(await send.deleteForEveryone(id, mine)).toBe(false);
    const after = list(id).find((m) => m.id === mine.id)!;
    expect(after.deleted).toBeUndefined();
    expect(after.body).toBe('keep me');
    expect(after.status).toBe('read');
    expect(after.reactions.map((r) => r.emoji)).toEqual(['👍']);
  });

  it('a failed delete does not bring back a reaction someone took back meanwhile', async () => {
    const watch = new ReactionWatch();
    const { send, backend, stores, conv, list, history, selfId } = await setup({
      reactionWatch: watch,
    });
    const id = conv('dm-ines');
    await history.open(id);
    await send.send(draft(id, 'keep me'));
    const sent = list(id).at(-1)!;
    const reacted = { ...sent, reactions: [{ emoji: '👍', authorId: 'peer', at: NOW }] };
    stores.messages.getState().update(id, sent.id, () => reacted);
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
    vi.spyOn(backend, 'deleteForEveryone').mockImplementation(async () => {
      // While the delete is in flight the peer takes their reaction back.
      backend.emit('reaction', {
        conversationId: id,
        targetAuthorId: selfId,
        targetSentAt: sent.sentAt,
        reaction: { emoji: '👍', authorId: 'peer', at: NOW + 1 },
        remove: true,
      });
      await flush();
      return Promise.reject(new Error('offline'));
    });
    expect(await send.deleteForEveryone(id, reacted)).toBe(false);
    const after = list(id).find((m) => m.id === sent.id)!;
    expect(after.deleted).toBeUndefined();
    expect(after.reactions).toEqual([]);
  });

  it('keeps held operations when the page they were applied to fails to store', async () => {
    const { backend, repository, stores, scheduler, conv, memberOf, onError } = await setup({
      noServerHistory: true,
    });
    const id = conv('crux');
    const old = incoming(id, memberOf(id), 500, { historyCursor: 'snapshot:1' });
    const pendingOps = new PendingOpsBuffer();
    pendingOps.hold(old.id, (m) => applyDelete(m), scheduler.now());
    Object.assign(backend, {
      fetchHistory: vi.fn().mockResolvedValue({ messages: [old], hasMoreBefore: false }),
    });
    backend.capabilities.setFeature('history', true);
    const history = new HistoryService({
      backend,
      repository,
      stores,
      pendingOps,
      clock: scheduler,
      pageSize: 20,
      onError,
    });
    vi.spyOn(repository, 'upsertMany').mockRejectedValueOnce(new Error('disk full'));
    await history.open(id).catch(() => undefined);
    expect(pendingOps.size).toBe(1);
    await history.open(id);
    expect((await repository.get(old.id))?.deleted).toBe(true);
    expect(pendingOps.size).toBe(0);
  });

  it('throttles typing and honours the setting and guards', async () => {
    let allow = true;
    const pipeline: DraftPipeline = {
      transform: (d) => Promise.resolve(d),
      allowsTyping: () => allow,
    };
    const { send, backend, scheduler, stores, conv } = await setup({ pipeline });
    const id = conv('dm-ines');
    await send.setTyping(id, true);
    await send.setTyping(id, true);
    scheduler.advance(10_000);
    await send.setTyping(id, true);
    await send.setTyping(id, false);
    await send.setTyping(id, false);
    expect(backend.typingSent.map((t) => t.typing)).toEqual([true, true, false]);
    allow = false;
    await send.setTyping(id, true);
    stores.settings.getState().update('behaviour', { sendTypingIndicators: false });
    allow = true;
    await send.setTyping(id, true);
    expect(backend.typingSent).toHaveLength(3);
  });
});

describe('best-effort typing indicator', () => {
  it('a failed typing send is quiet: no onError, no console.error', async () => {
    const { send, backend, onError, conv } = await setup();
    const spy = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    vi.spyOn(backend, 'setTyping').mockRejectedValue(new Error('+15551234567 unreachable'));
    await send.setTyping(conv('dm-ines'), true);
    expect(onError).not.toHaveBeenCalled();
    expect(spy).not.toHaveBeenCalled();
    spy.mockRestore();
  });
});

describe('HistoryService', () => {
  it.each([undefined, 'snapshot:9007199254740993'])(
    'passes boundary identity and any persisted cursor (%s)',
    async (cursor) => {
      const { history, backend, repository, conv, memberOf } = await setup({
        noServerHistory: true,
      });
      const id = conv('crux');
      const message = incoming(id, memberOf(id), 1000, {
        ...(cursor ? { historyCursor: cursor } : {}),
      });
      await repository.upsertMany([message], { backfill: false, merge: (existing) => existing });
      const fetchHistory = vi.fn().mockResolvedValue({ messages: [], hasMoreBefore: false });
      Object.assign(backend, { fetchHistory });
      backend.capabilities.setFeature('history', true);
      backend.capabilities.setFeature('history', true);
      await history.open(id);
      expect(fetchHistory).toHaveBeenCalledWith(id, {
        before: 1000,
        beforeId: message.id,
        ...(cursor ? { beforeCursor: cursor } : {}),
        limit: 19,
      });
    },
  );

  it('applies a delete and a reaction held for a message that backfill brings in much later', async () => {
    const { backend, repository, stores, scheduler, conv, memberOf, list, onError } = await setup({
      noServerHistory: true,
    });
    const id = conv('crux');
    const author = memberOf(id);
    const old = incoming(id, author, 500, { historyCursor: 'snapshot:1' });
    const reacted = incoming(id, author, 600, { historyCursor: 'snapshot:2' });
    const pendingOps = new PendingOpsBuffer();
    pendingOps.hold(old.id, (m) => applyDelete(m), scheduler.now());
    pendingOps.hold(
      reacted.id,
      (m) => ({
        ...m,
        reactions: applyReaction(m.reactions, { emoji: '👍', authorId: author, at: 5 }, false),
      }),
      scheduler.now(),
    );
    // Hours later (the old limit was five minutes).
    scheduler.advance(6 * 60 * 60_000);
    const fetchHistory = vi
      .fn()
      .mockResolvedValue({ messages: [old, reacted], hasMoreBefore: false });
    Object.assign(backend, { fetchHistory });
    backend.capabilities.setFeature('history', true);
    const history = new HistoryService({
      backend,
      repository,
      stores,
      pendingOps,
      clock: scheduler,
      pageSize: 20,
      onError,
    });
    await history.open(id);
    expect((await repository.get(old.id))?.deleted).toBe(true);
    expect((await repository.get(reacted.id))?.reactions).toHaveLength(1);
    expect(list(id).find((m) => m.id === old.id)?.deleted).toBe(true);
    expect(pendingOps.size).toBe(0);
  });

  it('never shows a message already past its expiry, and has it purged', async () => {
    const { backend, repository, stores, scheduler, conv, memberOf, list, onError } = await setup({
      noServerHistory: true,
    });
    const id = conv('crux');
    const author = memberOf(id);
    const due = incoming(id, author, 500, { expiresAt: scheduler.now() - 1 });
    const live = incoming(id, author, 600, { expiresAt: scheduler.now() + 60_000 });
    await repository.upsertMany([due, live], { backfill: false, merge: (existing) => existing });
    const purgePastDue = vi.fn();
    const history = new HistoryService({
      backend,
      repository,
      stores,
      clock: scheduler,
      purgePastDue,
      pageSize: 20,
      onError,
    });
    await history.open(id);
    expect(list(id).map((m) => m.id)).toEqual([live.id]);
    expect(purgePastDue).toHaveBeenCalled();
  });

  it('never shows a backfilled message already past its expiry, and has it purged', async () => {
    const { backend, repository, stores, scheduler, conv, memberOf, list, onError } = await setup({
      noServerHistory: true,
    });
    const id = conv('crux');
    const author = memberOf(id);
    const due = incoming(id, author, 500, {
      expiresAt: scheduler.now() - 1000,
      historyCursor: 'c1',
    });
    const live = incoming(id, author, 600, {
      expiresAt: scheduler.now() + 60_000,
      historyCursor: 'c2',
    });
    Object.assign(backend, {
      fetchHistory: vi.fn().mockResolvedValue({ messages: [due, live], hasMoreBefore: false }),
    });
    backend.capabilities.setFeature('history', true);
    const purgePastDue = vi.fn();
    const history = new HistoryService({
      backend,
      repository,
      stores,
      clock: scheduler,
      purgePastDue,
      pageSize: 20,
      onError,
    });
    await history.open(id);
    expect(list(id).map((m) => m.id)).toEqual([live.id]);
    expect(purgePastDue).toHaveBeenCalled();
  });

  it('a load that resolves after its conversation was closed and reopened is not current', async () => {
    const { repository, stores, history, conv } = await setup({
      maxOpenConversations: 1,
      noServerHistory: true,
    });
    const a = conv('crux');
    const b = conv('dm-ines');
    const page = repository.page.bind(repository);
    const gates: (() => void)[] = [];
    vi.spyOn(repository, 'page').mockImplementation(async (target, query) => {
      if (target === a && gates.length < 2)
        await new Promise<void>((resolve) => gates.push(resolve));
      return page(target, query);
    });
    const first = history.open(a);
    await flush();
    await history.open(b); // evicts a while its load is in flight
    const second = history.open(a);
    await flush();
    expect(gates).toHaveLength(2);
    gates[0]?.();
    await first;
    await flush();
    const w = stores.messages.getState().windows[a];
    expect(w?.loaded).toBeFalsy();
    expect(w?.loading).toBe(true);
    gates[1]?.();
    await second;
    expect(stores.messages.getState().windows[a]?.loaded).toBe(true);
  });

  describe('legacy history stickers', () => {
    const legacy = (id: ConversationId, authorId: string, sentAt: number): Message =>
      incoming(id, authorId, sentAt, {
        body: '🌸',
        historyCursor: 'snapshot:10',
        attachments: [{ id: 'history:snapshot:10:sticker:0', contentType: 'image/webp' }],
        reactions: [{ emoji: '👍', authorId: 'someone', at: 5 }],
        status: 'read',
      });
    const remappedOf = (m: Message): Message => ({
      ...m,
      body: '',
      attachments: [],
      reactions: [],
      status: 'sent',
      sticker: {
        packId: '0102',
        stickerId: 3,
        emoji: '🌸',
        backupAttachment: { id: 'history:snapshot:10:sticker:0', contentType: 'image/webp' },
      },
    });

    it('upgrades an old-shape cached sticker on load, keeping every local field', async () => {
      const { history, backend, repository, conv, memberOf, list } = await setup({
        noServerHistory: true,
      });
      const id = conv('crux');
      const row = legacy(id, memberOf(id), 1000);
      await repository.upsertMany([row], { backfill: false, merge: (existing) => existing });
      const before = await repository.get(row.id);
      const remapHistoryMessages = vi.fn((m: readonly Message[]) =>
        Promise.resolve(m.map(remappedOf)),
      );
      Object.assign(backend, { remapHistoryMessages });
      backend.capabilities.setFeature('historyArchive', true);
      await history.open(id);
      expect(remapHistoryMessages).toHaveBeenCalledTimes(1);
      const shown = list(id)[0];
      expect(shown?.sticker).toMatchObject({ packId: '0102', stickerId: 3 });
      expect(shown?.attachments).toEqual([]);
      expect(shown?.body).toBe('');
      const stored = await repository.get(row.id);
      expect(stored).toEqual(shown);
      // Local state and place in the timeline survive the upgrade.
      expect(stored).toMatchObject({
        seq: before?.seq,
        status: 'read',
        reactions: [{ emoji: '👍', authorId: 'someone', at: 5 }],
        historyCursor: 'snapshot:10',
      });
    });

    it('leaves the row alone when the archive cannot supply it, and does not re-ask', async () => {
      const { history, backend, repository, conv, memberOf, list } = await setup({
        noServerHistory: true,
      });
      const id = conv('crux');
      const row = legacy(id, memberOf(id), 1000);
      await repository.upsertMany([row], { backfill: false, merge: (existing) => existing });
      const remapHistoryMessages = vi.fn(() => Promise.resolve([]));
      Object.assign(backend, { remapHistoryMessages });
      backend.capabilities.setFeature('historyArchive', true);
      await history.open(id);
      await history.jumpToPresent(id);
      expect(list(id)).toHaveLength(1);
      expect(list(id)[0]).toMatchObject({ body: '🌸', attachments: row.attachments });
      expect(list(id)[0]).not.toHaveProperty('sticker');
      expect(remapHistoryMessages).toHaveBeenCalledTimes(1);
    });

    it('keeps the row when the re-map fails, and never asks for rows already upgraded', async () => {
      const { history, backend, repository, conv, memberOf, list, onError } = await setup({
        noServerHistory: true,
      });
      const id = conv('crux');
      const plain = incoming(id, memberOf(id), 900);
      const row = legacy(id, memberOf(id), 1000);
      await repository.upsertMany([plain, row], {
        backfill: false,
        merge: (existing) => existing,
      });
      const remapHistoryMessages = vi.fn((m: readonly Message[]) => {
        expect(m.map((x) => x.id)).toEqual([row.id]); // only the legacy row
        return Promise.reject(new Error('archive unavailable'));
      });
      Object.assign(backend, { remapHistoryMessages });
      backend.capabilities.setFeature('historyArchive', true);
      await history.open(id);
      expect(list(id).map((m) => m.id)).toEqual([plain.id, row.id]);
      expect(onError).toHaveBeenCalled();
    });
  });

  it('persists a viewed timer deadline without starting it during loading', async () => {
    const { history, backend, sync, repository, conv, memberOf, list } = await setup({
      noServerHistory: true,
    });
    const id = conv('crux');
    const message = incoming(id, memberOf(id), 1000, {
      historyCursor: 'snapshot:3',
      expiresAfterReadMs: 5000,
    });
    await repository.upsertMany([message], { backfill: false, merge: (existing) => existing });
    const readHistory = vi
      .fn()
      .mockResolvedValue([{ id: message.id, expiresAt: NOW + 5000, unavailable: false }]);
    Object.assign(backend, { readHistory });
    backend.capabilities.setFeature('historyArchive', true);
    await history.open(id);
    expect(readHistory).not.toHaveBeenCalled();
    await sync.readHistoryMessages(id, [message.id]);
    expect(readHistory).toHaveBeenCalledWith([{ id: message.id, cursor: 'snapshot:3' }]);
    expect(await repository.get(message.id)).toMatchObject({ expiresAt: NOW + 5000 });
    expect(list(id)[0]).not.toHaveProperty('expiresAfterReadMs');
    await sync.readHistoryMessages(id, [message.id]);
    expect(readHistory).toHaveBeenCalledTimes(1);
  });

  it('loads the newest page and backfills older pages from the backend', async () => {
    const { stores, history, backend, conv, list } = await setup();
    const id = conv('crux');
    const full = backend.world.histories.get(id)!;
    await history.open(id);
    expect(list(id).map((m) => m.id)).toEqual(full.slice(-20).map((m) => m.id));
    for (let i = 0; i < 10 && stores.messages.getState().windows[id]?.hasMoreBefore; i++) {
      await history.loadOlder(id);
    }
    expect(list(id).map((m) => m.id)).toEqual(full.map((m) => m.id));
    expect(stores.messages.getState().windows[id]).toMatchObject({
      hasMoreBefore: false,
      loading: false,
    });
  });

  it('never backfills a deleted message request back into the repository', async () => {
    const { stores, history, backend, repository, conv } = await setup();
    const id = conv('crux');
    await history.open(id);
    const before = await repository.count(id);
    const fetchHistory = vi.spyOn(backend, 'fetchHistory');

    stores.local.getState().markDeleted(id, NOW);
    await repository.deleteConversation(id);
    await history.loadOlder(id);

    expect(fetchHistory).not.toHaveBeenCalled();
    expect(before).toBeGreaterThan(0);
    expect(await repository.count(id)).toBe(0);
  });

  it('jumps to an old message, pages forward, and re-anchors to the present', async () => {
    const { stores, history, backend, sync, conv, list, memberOf } = await setup();
    const id = conv('crux');
    await history.open(id);
    for (let i = 0; i < 3; i++) await history.loadOlder(id);
    const all = list(id);
    const target = all[5]!;

    expect(await history.jumpTo(id, target.id)).toBe(true);
    const w = () => stores.messages.getState().windows[id]!;
    expect(w()).toMatchObject({ anchoredToPresent: false, hasMoreAfter: true });
    expect(list(id).map((m) => m.id)).toContain(target.id);
    // Live messages don't get spliced into a detached window…
    backend.deliver(incoming(id, memberOf(id), NOW + 7));
    await sync.idle();
    expect(list(id).some((m) => m.sentAt === NOW + 7)).toBe(false);
    // …paging forward eventually reaches the present and re-anchors.
    for (let i = 0; i < 10 && !w().anchoredToPresent; i++) await history.loadNewer(id);
    expect(w().anchoredToPresent).toBe(true);
    expect(list(id).at(-1)?.sentAt).toBe(NOW + 7);

    await history.jumpTo(id, target.id);
    await history.jumpToPresent(id);
    expect(w().anchoredToPresent).toBe(true);
    expect(await history.jumpTo(id, messageId('nobody', 1))).toBe(false);
  });

  it('finds the first message of a conversation, however little of it is loaded', async () => {
    const { history, conv, memberOf, list, repository } = await setup();
    const id = conv('crux');
    await repository.deleteConversation(id);
    expect(await history.firstMessage(id)).toBeNull();
    const all = Array.from({ length: 45 }, (_, i) => incoming(id, memberOf(id), NOW + i));
    await repository.upsertMany(all, { backfill: false, merge: (existing) => existing });
    await history.open(id);
    expect(list(id).some((m) => m.id === all[0]!.id)).toBe(false);
    expect(await history.firstMessage(id)).toBe(all[0]!.id);
  });

  it('snapshots the unread marker on open, unaffected by later auto-read', async () => {
    const { stores, history, sync, conv } = await setup();
    const id = conv('orchard-eng');
    const cursor = stores.conversations.getState().readCursors[id];
    await history.open(id);
    await sync.markConversationRead(id);
    expect(stores.conversations.getState().readCursors[id]).not.toBe(cursor);
    expect(stores.ui.getState().unreadMarkers[id]).toBe(cursor);
  });

  it('coalesces concurrent loads', async () => {
    const { history, repository, conv } = await setup();
    const id = conv('crux');
    await history.open(id);
    const spy = vi.spyOn(repository, 'page');
    await Promise.all([history.loadOlder(id), history.loadOlder(id)]);
    expect(spy).toHaveBeenCalledTimes(1);
  });

  it('closes the least-recently-opened conversation past the cap', async () => {
    const { stores, history, conv } = await setup({ maxOpenConversations: 3 });
    const a = conv('crux');
    const b = conv('dm-ines');
    const c = conv('dm-tavi');
    const d = conv('books');
    const e = conv('orchard-eng');
    const loaded = (id: ConversationId) => stores.messages.getState().windows[id]?.loaded;

    await history.open(a);
    await history.open(b);
    await history.open(c);
    expect([loaded(a), loaded(b), loaded(c)]).toEqual([true, true, true]);

    // A 4th conversation past the cap of 3 closes the least-recently-opened one (`a`).
    await history.open(d);
    expect(stores.messages.getState().windows[a]).toBeUndefined();
    expect([loaded(b), loaded(c), loaded(d)]).toEqual([true, true, true]);

    // Reopening `a` works normally, bumps it back to most-recently-opened, and
    // (now 4 distinct conversations deep again) closes the next-oldest (`b`).
    await history.open(a);
    expect(loaded(a)).toBe(true);
    expect(stores.messages.getState().windows[b]).toBeUndefined();

    // `c` is now the oldest and closes next; `b` stays closed, not resurrected.
    await history.open(e);
    expect(stores.messages.getState().windows[c]).toBeUndefined();
    expect(stores.messages.getState().windows[b]).toBeUndefined();
    expect([loaded(d), loaded(a), loaded(e)]).toEqual([true, true, true]);
  });
});
