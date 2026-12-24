import { describe, expect, it, vi } from 'vitest';
import { MockBackend } from '@/core/backend/mock';
import type { BackendEvents } from '@/core/backend';
import { messageId, type ConversationId, type Message } from '@/core/domain';
import { ManualScheduler } from '@/core/lib';
import { MemoryMessageRepository } from '@/core/persistence';
import { createStores } from '@/core/stores';
import { SyncService } from './SyncService';

// snowdrop-daemon tells a message again until Snowdrop has acknowledged storing it, so everything a
// backend event does has to be safe to do twice: in the order it was first told, after it was stored.

const NOW = Date.UTC(2026, 8, 30, 15, 30);

async function setup() {
  const scheduler = new ManualScheduler(NOW);
  const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
  const repository = new MemoryMessageRepository();
  const stores = createStores();
  const onError = vi.fn();
  const sync = new SyncService({
    backend,
    repository,
    stores,
    clock: scheduler,
    scheduler,
    onError,
  });
  await sync.start();
  await sync.idle();
  const conv = backend.world.conversationIds.get('crux')!;
  const selfId = backend.world.self.id;
  const peer = backend.world.conversations.get(conv)!.memberIds.find((m) => m !== selfId)!;
  const emit = <K extends keyof BackendEvents>(event: K, payload: BackendEvents[K]) => {
    (backend as unknown as { emitter: { emit: (e: K, p: BackendEvents[K]) => void } }).emitter.emit(
      event,
      structuredClone(payload),
    );
  };
  return { backend, repository, stores, sync, onError, conv, selfId, peer, emit };
}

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
  body: `message ${sentAt - NOW}`,
  ranges: [],
  attachments: [],
  reactions: [],
  status: 'read',
  kind: 'normal',
  ...extra,
});

describe('a batch of events told a second time', () => {
  it('changes nothing, and announces and counts nothing twice', async () => {
    const { repository, stores, sync, onError, conv, selfId, peer, emit } = await setup();
    const arrived: string[] = [];
    const reacted: string[] = [];
    sync.on('messageArrived', ({ message }) => arrived.push(message.id));
    sync.on('reactionActivity', ({ kind, emoji }) => reacted.push(`${kind} ${emoji}`));

    const own = message(conv, selfId, NOW + 1, { status: 'sent' });
    emit('message', own);
    await sync.idle();

    const theirs = message(conv, peer, NOW + 2);
    const edited = message(conv, peer, NOW + 3);
    const deleted = message(conv, peer, NOW + 4);
    const timed = message(conv, peer, NOW + 5, { expiresAt: NOW + 3_600_000 });
    const batch = () => {
      for (const m of [theirs, edited, deleted, timed]) emit('message', m);
      emit('messageEdited', {
        conversationId: conv,
        authorId: peer,
        targetSentAt: edited.sentAt,
        body: 'edited',
        ranges: [],
        editedAt: NOW + 6,
      });
      emit('messageDeleted', {
        conversationId: conv,
        authorId: peer,
        targetSentAt: deleted.sentAt,
      });
      emit('reaction', {
        conversationId: conv,
        targetAuthorId: selfId,
        targetSentAt: own.sentAt,
        reaction: { emoji: '👍', authorId: peer, at: NOW + 7 },
        remove: false,
      });
      emit('receipt', { authorId: peer, sentAts: [own.sentAt], type: 'read' });
    };
    const state = async () => ({
      messages: await Promise.all(
        [own, theirs, edited, deleted, timed].map((m) => repository.get(m.id)),
      ),
      unread: structuredClone(stores.conversations.getState().unread[conv]),
      shown: [...(stores.messages.getState().windows[conv]?.ids ?? [])],
      activity: stores.conversations.getState().byId[conv]?.lastActivityAt,
    });

    batch();
    await sync.idle();
    const once = await state();
    const announced = [...arrived];
    expect(once.messages[2]?.body).toBe('edited');
    expect(once.messages[2]?.edits).toBe(1);
    expect(once.messages[3]?.deleted).toBe(true);
    expect(announced).toHaveLength(5);
    expect(reacted).toEqual(['react 👍']);

    batch();
    await sync.idle();
    expect(await state()).toEqual(once);
    expect(arrived).toEqual(announced);
    expect(reacted).toEqual(['react 👍']);
    expect(onError).not.toHaveBeenCalled();
  });
});
