/** What a replayed or out-of-order delivery must not change. */
import { describe, expect, it, vi } from 'vitest';
import { MockBackend } from '@/core/backend/mock';
import { noteServerReceived } from '@/core/backend';
import { messageId, systemMessageId, type ConversationId, type Message } from '@/core/domain';
import { ManualScheduler } from '@/core/lib';
import { createMemoryStorage, MemoryMessageRepository } from '@/core/persistence';
import { createStores } from '@/core/stores';
import { DeletedMessages } from './deletedMessages';
import { ExpiryService } from './ExpiryService';
import { ReceiptBuffer } from './ReceiptBuffer';
import { SyncService } from './SyncService';

const NOW = Date.UTC(2026, 8, 30, 15, 30);

const message = (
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

async function setup(deletedNow?: () => number) {
  const scheduler = new ManualScheduler(NOW);
  const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
  const repository = new MemoryMessageRepository();
  const stores = createStores();
  const onError = vi.fn();
  const deleted = new DeletedMessages(createMemoryStorage(), () => 'scope', deletedNow);
  const expiry = new ExpiryService({
    backend,
    repository,
    stores,
    clock: scheduler,
    scheduler,
    deleted,
    onError,
  });
  const sync = new SyncService({
    backend,
    repository,
    stores,
    clock: scheduler,
    scheduler,
    receipts: new ReceiptBuffer(),
    expiry,
    deleted,
    onError,
  });
  await sync.start();
  await sync.idle();
  const conv = backend.world.conversationIds.get('crux')!;
  const selfId = backend.world.self.id;
  const peer = backend.world.conversations.get(conv)!.memberIds.find((m) => m !== selfId)!;
  return { backend, repository, stores, sync, deleted, onError, conv, selfId, peer };
}

describe('a receipt that beats the phone’s copy of its own message', () => {
  it('is applied when that message arrives', async () => {
    const t = await setup();
    t.backend.emit('receipt', { authorId: t.peer, sentAts: [NOW + 5], type: 'read' });
    await t.sync.idle();
    t.backend.deliver(message(t.conv, t.selfId, NOW + 5, { status: 'sent' }));
    await t.sync.idle();
    const stored = await t.repository.get(messageId(t.selfId, NOW + 5));
    expect(stored?.status).toBe('read');
    expect(stored?.receipts?.[t.peer]?.status).toBe('read');
  });
});

describe('a replay after a restart', () => {
  it('does not bring back a message deleted for me', async () => {
    const t = await setup();
    t.deleted.addMessages([messageId(t.peer, NOW + 5)]);
    t.backend.deliver(message(t.conv, t.peer, NOW + 5));
    await t.sync.idle();
    expect(await t.repository.get(messageId(t.peer, NOW + 5))).toBeUndefined();
  });

  it('does not bring back a message that expired', async () => {
    const t = await setup();
    t.deleted.addExpired([messageId(t.peer, NOW + 5)]);
    t.backend.deliver(message(t.conv, t.peer, NOW + 5));
    await t.sync.idle();
    expect(await t.repository.get(messageId(t.peer, NOW + 5))).toBeUndefined();
  });

  it('does not hold back a live message because of its chat cleared mark', async () => {
    const t = await setup();
    t.deleted.clearUpTo(t.conv, NOW + 10);
    // The mark is the sender's clock for the message the phone named; another sender's clock can be
    // behind it, and a live message is new whatever its sent time says.
    t.backend.deliver(message(t.conv, t.peer, NOW + 5));
    await t.sync.idle();
    expect(await t.repository.get(messageId(t.peer, NOW + 5))).toBeDefined();
    t.backend.deliver(message(t.conv, t.peer, NOW + 11));
    await t.sync.idle();
    expect(await t.repository.get(messageId(t.peer, NOW + 11))).toBeDefined();
  });

  it('keeps an edit of a deleted message from bringing it back', async () => {
    const t = await setup();
    const id = messageId(t.peer, NOW + 5);
    t.deleted.addMessages([id]);
    t.backend.emit('messageEdited', {
      conversationId: t.conv,
      authorId: t.peer,
      targetSentAt: NOW + 5,
      body: 'edited',
      ranges: [],
      editedAt: NOW + 6,
    });
    await t.sync.idle();
    t.backend.deliver(message(t.conv, t.peer, NOW + 5));
    await t.sync.idle();
    expect(await t.repository.get(id)).toBeUndefined();
  });

  it('does not flip a verified key to untrusted for a safety-number line already seen', async () => {
    const t = await setup();
    const line = (sentAt: number): Message =>
      message(t.conv, t.peer, sentAt, {
        id: systemMessageId(t.peer, sentAt, 'safety-number'),
        kind: 'system',
        body: 'Safety number changed',
        systemAction: { kind: 'safety-number', contactId: t.peer },
      });
    t.backend.deliver(line(NOW + 5));
    await t.sync.idle();
    expect(t.stores.identities.getState().trustById[t.peer]).toBe('untrusted');
    // The user verified the new key; the same line arrives again.
    t.stores.identities.getState().setTrust(t.peer, 'verified');
    t.backend.deliver(line(NOW + 5));
    await t.sync.idle();
    expect(t.stores.identities.getState().trustById[t.peer]).toBe('verified');
    // A genuinely new key change still flips it.
    t.backend.deliver(line(NOW + 9));
    await t.sync.idle();
    expect(t.stores.identities.getState().trustById[t.peer]).toBe('untrusted');
  });
  it('flips a verified key to untrusted even when storing the line fails', async () => {
    const t = await setup();
    const line = message(t.conv, t.peer, NOW + 5, {
      id: systemMessageId(t.peer, NOW + 5, 'safety-number'),
      kind: 'system',
      body: 'Safety number changed',
      systemAction: { kind: 'safety-number', contactId: t.peer },
    });
    t.stores.identities.getState().setTrust(t.peer, 'verified');
    vi.spyOn(t.repository, 'upsert').mockRejectedValueOnce(new Error('disk full'));
    t.backend.deliver(line);
    await t.sync.idle();
    expect(t.stores.identities.getState().trustById[t.peer]).toBe('untrusted');
  });
});

describe('a chat deleted on the phone', () => {
  /** A new process over the same stored state: nothing remembered in memory. */
  async function restart(t: Awaited<ReturnType<typeof setup>>) {
    await t.sync.stop();
    const scheduler = new ManualScheduler(NOW);
    const expiry = new ExpiryService({
      backend: t.backend,
      repository: t.repository,
      stores: t.stores,
      clock: scheduler,
      scheduler,
      deleted: t.deleted,
      onError: t.onError,
    });
    const sync = new SyncService({
      backend: t.backend,
      repository: t.repository,
      stores: t.stores,
      clock: scheduler,
      scheduler,
      receipts: new ReceiptBuffer(),
      expiry,
      deleted: t.deleted,
      onError: t.onError,
    });
    await sync.start();
    await sync.idle();
    return sync;
  }

  const clearChat = (t: Awaited<ReturnType<typeof setup>>, newest: number): void => {
    t.backend.deliverDeleteForMe({
      messages: [],
      conversations: [
        {
          conversationId: t.conv,
          mostRecent: [{ authorId: t.peer, sentAt: newest }],
          mostRecentNonExpiring: [],
          isFullDelete: true,
        },
      ],
    });
  };

  it('does not come back when an older message of it is delivered again after a restart', async () => {
    const t = await setup();
    for (const at of [NOW + 1, NOW + 2, NOW + 3]) t.backend.deliver(message(t.conv, t.peer, at));
    await t.sync.idle();
    clearChat(t, NOW + 3);
    await t.sync.idle();
    expect(await t.repository.get(messageId(t.peer, NOW + 2))).toBeUndefined();
    const sync = await restart(t);
    t.backend.deliver(message(t.conv, t.peer, NOW + 2));
    await sync.idle();
    expect(await t.repository.get(messageId(t.peer, NOW + 2))).toBeUndefined();
  });

  it('keeps a new message with an old sent time (slow sender clock) but drops a replay by server time', async () => {
    const t = await setup();
    t.deleted.clearUpTo(t.conv, NOW + 10);
    const fresh = message(t.conv, t.peer, NOW + 5);
    noteServerReceived(fresh, NOW + 20);
    t.backend.emit('message', fresh);
    const replay = message(t.conv, t.peer, NOW + 6);
    noteServerReceived(replay, NOW + 8);
    t.backend.emit('message', replay);
    await t.sync.idle();
    expect(await t.repository.get(fresh.id)).toBeDefined();
    expect(await t.repository.get(replay.id)).toBeUndefined();
  });

  it.each([
    ['an hour ahead', NOW + 3_600_000],
    ['in the year 2100', Date.UTC(2100, 0, 1)],
  ])('keeps later messages when the phone named a message dated %s', async (_label, anchor) => {
    const t = await setup(() => NOW);
    t.backend.deliverDeleteForMe({
      messages: [],
      conversations: [
        {
          conversationId: t.conv,
          mostRecent: [{ authorId: t.peer, sentAt: anchor }],
          mostRecentNonExpiring: [],
          isFullDelete: true,
        },
      ],
      serverAt: NOW,
    });
    await t.sync.idle();
    const fresh = message(t.conv, t.peer, NOW + 60_000);
    noteServerReceived(fresh, NOW + 60_000);
    t.backend.emit('message', fresh);
    await t.sync.idle();
    expect(await t.repository.get(fresh.id)).toBeDefined();
  });

  it('clamps the mark to its arrival here when the sync carries no server time', async () => {
    const t = await setup(() => NOW);
    t.backend.deliverDeleteForMe({
      messages: [],
      conversations: [
        {
          conversationId: t.conv,
          mostRecent: [{ authorId: t.peer, sentAt: Date.UTC(2100, 0, 1) }],
          mostRecentNonExpiring: [],
          isFullDelete: true,
        },
      ],
    });
    await t.sync.idle();
    expect(t.deleted.clearedUpTo(t.conv)).toBe(NOW);
  });

  it('still hides a replay of the cleared messages after a restart, with the mark clamped', async () => {
    const t = await setup(() => NOW);
    const old = message(t.conv, t.peer, NOW - 5_000);
    noteServerReceived(old, NOW - 4_000);
    t.backend.emit('message', old);
    await t.sync.idle();
    t.backend.deliverDeleteForMe({
      messages: [],
      conversations: [
        {
          conversationId: t.conv,
          mostRecent: [
            { authorId: t.peer, sentAt: NOW - 5_000 },
            { authorId: t.peer, sentAt: NOW + 3_600_000 },
          ],
          mostRecentNonExpiring: [],
          isFullDelete: true,
        },
      ],
      serverAt: NOW,
    });
    await t.sync.idle();
    expect(await t.repository.get(old.id)).toBeUndefined();
    await t.sync.stop();
    const replay = message(t.conv, t.peer, NOW - 5_000);
    noteServerReceived(replay, NOW - 4_000);
    await t.sync.start();
    t.backend.emit('message', replay);
    await t.sync.idle();
    expect(await t.repository.get(replay.id)).toBeUndefined();
  });
});
