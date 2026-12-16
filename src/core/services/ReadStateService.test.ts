import { describe, expect, it, vi } from 'vitest';
import { MockBackend } from '@/core/backend/mock';
import { messageId, type ConversationId, type Message } from '@/core/domain';
import { ManualScheduler } from '@/core/lib';
import { MemoryMessageRepository } from '@/core/persistence';
import { createStores } from '@/core/stores';
import { appendLocalSystemLine } from './localSystemLine';
import { ReadStateService } from './ReadStateService';
import { SyncService } from './SyncService';

const NOW = Date.UTC(2026, 8, 30, 15, 30);

const incoming = (conversationId: ConversationId, authorId: string, sentAt: number): Message => ({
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
});

async function setup() {
  const scheduler = new ManualScheduler(NOW);
  const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
  backend.capabilities.setFeature('readSync', true);
  const repository = new MemoryMessageRepository();
  const stores = createStores();
  const onError = vi.fn();
  const schedulePurge = vi.fn();
  const readState = new ReadStateService({
    backend,
    repository,
    stores,
    clock: scheduler,
    scheduler,
    schedulePurge,
  });
  const sync = new SyncService({
    backend,
    repository,
    stores,
    clock: scheduler,
    scheduler,
    readState,
    onError,
  });
  await sync.start();
  const conv = backend.world.conversationIds.get('crux')!;
  const selfId = backend.world.self.id;
  const peer = backend.world.conversations.get(conv)!.memberIds.find((m) => m !== selfId)!;
  return { scheduler, backend, repository, stores, readState, sync, onError, conv, selfId, peer };
}

describe('ReadStateService', () => {
  it('is the one SyncService marks read through when it is handed one', async () => {
    const { readState, sync, conv } = await setup();
    const spy = vi.spyOn(readState, 'markConversationRead');
    await sync.markConversationRead(conv);
    expect(spy).toHaveBeenCalledWith(conv);
  });

  it('a message of the user’s own from another device moves the read position to it', async () => {
    const { backend, stores, sync, repository, conv, selfId } = await setup();
    stores.ui.getState().setWindowFocused(false);
    backend.deliver(incoming(conv, selfId, NOW + 5));
    await sync.idle();
    const stored = await repository.get(messageId(selfId, NOW + 5));
    expect(stored?.seq).toBeDefined();
    expect(stores.conversations.getState().readCursors[conv]).toBe(stored!.seq);
  });

  it('a receipt that failed for some recipients is quiet too', async () => {
    const { backend, stores, sync, readState, onError, conv, peer } = await setup();
    const spy = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    stores.ui.getState().setWindowFocused(false);
    backend.deliver(incoming(conv, peer, NOW + 1));
    await sync.idle();
    vi.spyOn(backend, 'markRead').mockResolvedValue({
      receipt: 'unknown',
      sync: 'unknown',
      failure: { error: new Error('boom'), failed: 1, of: 2 },
    });
    await readState.markConversationRead(conv);
    await readState.waitForReceipts();
    expect(onError).not.toHaveBeenCalled();
    expect(spy).not.toHaveBeenCalled();
    spy.mockRestore();
  });

  it('a read receipt that fails is quiet: no onError, no console.error', async () => {
    const { backend, stores, sync, readState, onError, conv, peer } = await setup();
    const spy = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    stores.ui.getState().setWindowFocused(false);
    backend.deliver(incoming(conv, peer, NOW + 1));
    await sync.idle();
    vi.spyOn(backend, 'markRead').mockRejectedValue(new Error('+15551234567 unreachable'));
    await readState.markConversationRead(conv);
    await readState.waitForReceipts();
    expect(onError).not.toHaveBeenCalled();
    expect(spy).not.toHaveBeenCalled();
    spy.mockRestore();
  });

  describe('a read that could not be sent while the connection was down', () => {
    async function unreadFrom(
      ctx: Awaited<ReturnType<typeof setup>>,
      conversation: ConversationId,
      author: string,
      sentAt: number,
    ) {
      ctx.stores.ui.getState().setWindowFocused(false);
      ctx.backend.deliver(incoming(conversation, author, sentAt));
      await ctx.sync.idle();
    }
    const refsOf = (call: unknown[]) =>
      (call[1] as { sentAt: number }[])
        .map((m) => m.sentAt)
        .filter((sentAt) => sentAt >= NOW)
        .sort();

    it('is sent once the connection is back, and only once', async () => {
      const ctx = await setup();
      const { backend, readState, conv, peer } = ctx;
      await unreadFrom(ctx, conv, peer, NOW + 1);
      const markRead = vi
        .spyOn(backend, 'markRead')
        .mockRejectedValueOnce(new Error('Not connected'));
      await readState.markConversationRead(conv);
      expect(markRead).toHaveBeenCalledTimes(1);
      readState.resendFailedReads();
      await readState.waitForReceipts();
      expect(markRead).toHaveBeenCalledTimes(2);
      expect(refsOf(markRead.mock.calls[1]!)).toEqual([NOW + 1]);
      readState.resendFailedReads();
      await readState.waitForReceipts();
      expect(markRead).toHaveBeenCalledTimes(2);
    });

    it('sends no receipt for a failed read in a chat blocked since, only the sync', async () => {
      const ctx = await setup();
      const { backend, readState, conv, peer, stores } = ctx;
      await unreadFrom(ctx, conv, peer, NOW + 1);
      const markRead = vi
        .spyOn(backend, 'markRead')
        .mockRejectedValueOnce(new Error('Not connected'));
      await readState.markConversationRead(conv);
      expect(markRead.mock.calls[0]?.[2]).toBeUndefined();
      stores.conversations
        .getState()
        .upsert({ ...stores.conversations.getState().byId[conv]!, blocked: true });
      readState.resendFailedReads();
      await readState.waitForReceipts();
      expect(markRead).toHaveBeenCalledTimes(2);
      expect(markRead.mock.calls[1]?.[2]).toEqual({ syncOnly: true });
    });

    it('is sent when the backend comes back online', async () => {
      const ctx = await setup();
      const { backend, readState, conv, peer, scheduler } = ctx;
      await unreadFrom(ctx, conv, peer, NOW + 1);
      const markRead = vi
        .spyOn(backend, 'markRead')
        .mockRejectedValueOnce(new Error('Not connected'));
      await readState.markConversationRead(conv);
      await backend.disconnect();
      void backend.connect();
      await vi.waitFor(() => {
        scheduler.advance(1);
        expect(markRead).toHaveBeenCalledTimes(2);
      });
    });

    it('is coalesced per chat: later failed reads join it in one call', async () => {
      const ctx = await setup();
      const { backend, readState, conv, peer } = ctx;
      const markRead = vi.spyOn(backend, 'markRead').mockRejectedValue(new Error('Not connected'));
      await unreadFrom(ctx, conv, peer, NOW + 1);
      await readState.markConversationRead(conv);
      await unreadFrom(ctx, conv, peer, NOW + 2);
      await readState.markConversationRead(conv);
      markRead.mockResolvedValue(undefined);
      readState.resendFailedReads();
      await readState.waitForReceipts();
      expect(markRead).toHaveBeenCalledTimes(3);
      expect(refsOf(markRead.mock.calls[2]!)).toEqual([NOW + 1, NOW + 2]);
    });

    it('goes along with the next read that is sent, in the chat it failed in', async () => {
      const ctx = await setup();
      const { backend, readState, conv, peer } = ctx;
      const markRead = vi
        .spyOn(backend, 'markRead')
        .mockRejectedValueOnce(new Error('Not connected'));
      await unreadFrom(ctx, conv, peer, NOW + 1);
      await readState.markConversationRead(conv);
      await unreadFrom(ctx, conv, peer, NOW + 2);
      await readState.markConversationRead(conv);
      expect(markRead).toHaveBeenCalledTimes(2);
      expect(refsOf(markRead.mock.calls[1]!)).toEqual([NOW + 1, NOW + 2]);
      readState.resendFailedReads();
      await readState.waitForReceipts();
      expect(markRead).toHaveBeenCalledTimes(2);
    });

    it('goes out after a read in another chat gets through', async () => {
      const ctx = await setup();
      const { backend, readState, conv, peer } = ctx;
      const other = backend.world.conversationIds.get('dm-tavi')!;
      const otherPeer = backend.world.conversations
        .get(other)!
        .memberIds.find((m) => m !== ctx.selfId)!;
      const markRead = vi
        .spyOn(backend, 'markRead')
        .mockRejectedValueOnce(new Error('Not connected'));
      await unreadFrom(ctx, conv, peer, NOW + 1);
      await readState.markConversationRead(conv);
      await unreadFrom(ctx, other, otherPeer, NOW + 2);
      await readState.markConversationRead(other);
      await readState.waitForReceipts();
      await vi.waitFor(() => {
        expect(markRead).toHaveBeenCalledTimes(3);
      });
      expect(markRead.mock.calls.map((c) => c[0])).toEqual([conv, other, conv]);
    });

    it('is forgotten when the session is torn down', async () => {
      const ctx = await setup();
      const { backend, readState, conv, peer } = ctx;
      const markRead = vi
        .spyOn(backend, 'markRead')
        .mockRejectedValueOnce(new Error('Not connected'));
      await unreadFrom(ctx, conv, peer, NOW + 1);
      await readState.markConversationRead(conv);
      readState.teardown();
      readState.resendFailedReads();
      await readState.waitForReceipts();
      expect(markRead).toHaveBeenCalledTimes(1);
    });
  });

  it('stopping waits only briefly on a receipt that hangs', async () => {
    const { backend, stores, sync, readState, scheduler, conv, peer } = await setup();
    stores.ui.getState().setWindowFocused(false);
    backend.deliver(incoming(conv, peer, NOW + 1));
    await sync.idle();
    const markRead = vi.spyOn(backend, 'markRead').mockImplementation(() => new Promise(() => {}));
    void readState.markConversationRead(conv);
    await vi.waitFor(() => {
      expect(markRead).toHaveBeenCalled();
    });
    const waited = readState.waitForReceipts();
    scheduler.advance(2_000);
    await waited;
  });
});

describe('appendLocalSystemLine', () => {
  it('stores and shows the line, and leaves what is unread unread and the read position where it was', async () => {
    const { backend, repository, stores, sync, scheduler, conv, peer, selfId } = await setup();
    stores.ui.getState().setWindowFocused(false);
    backend.deliver(incoming(conv, peer, NOW + 1));
    await sync.idle();
    const unread = stores.conversations.getState().unread[conv];
    const cursor = stores.conversations.getState().readCursors[conv];
    expect(unread?.count).toBeGreaterThan(0);
    await appendLocalSystemLine(
      { repository, stores, clock: scheduler },
      { conversationId: conv, authorId: selfId, text: 'You did a thing', tag: 'thing' },
    );
    const last = stores.conversations.getState().lastMessage[conv];
    expect(last?.kind).toBe('system');
    expect(last?.systemText).toBe('You did a thing');
    expect(stores.conversations.getState().unread[conv]).toEqual(unread);
    expect(stores.conversations.getState().readCursors[conv]).toBe(cursor);
  });
});
