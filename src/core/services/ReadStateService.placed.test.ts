/** Read state of history placed after linking again: as the phone says, not as its position says. */
import { describe, expect, it } from 'vitest';
import { directConversationId, messageId, type Message } from '@/core/domain';
import { makeMessage } from '@/core/domain/testing';
import { MemoryMessageRepository } from '@/core/persistence';
import { createStores } from '@/core/stores';
import { ReadStateService, type ReadStateServiceDeps } from './ReadStateService';

const CHAT = directConversationId('ada');

const message = (sentAt: number, extra: Partial<Message> = {}): Message => {
  const { seq: _seq, ...m } = makeMessage({
    id: messageId('ada', sentAt),
    authorId: 'ada',
    conversationId: CHAT,
    sentAt,
    ...extra,
  });
  return m;
};

/** 1 and 2 stored and read, 9 arrived since; 3..5 come with the phone's history. */
async function setup(gap: Message[], readTo: 2 | 9) {
  const repository = new MemoryMessageRepository();
  const stores = createStores();
  await repository.upsertMany([message(1), message(2), message(9)], {
    backfill: false,
    merge: (_, m) => m,
  });
  const seqOf = async (sentAt: number) => (await repository.get(messageId('ada', sentAt)))!.seq!;
  stores.conversations.getState().setReadCursors({ [CHAT]: await seqOf(readTo) });
  let placed: Message[] = [];
  await repository.upsertMany(gap, {
    backfill: true,
    merge: (m) => m,
    place: (messages) => {
      placed = messages.map((m) => ({ ...m, ...gap.find((g) => g.id === m.id), seq: m.seq! }));
    },
  });
  const service = new ReadStateService({
    repository,
    stores,
    selfId: () => 'me',
  } as unknown as ReadStateServiceDeps);
  await service.settlePlaced(CHAT, placed);
  const cursor = stores.conversations.getState().readCursors[CHAT]!;
  expect((await repository.getReadCursors()).get(CHAT) ?? cursor).toBe(cursor);
  return (await repository.listAfter(CHAT, cursor)).map((m) => m.sentAt);
}

const unread = { phoneUnread: true as const };

describe('read state of placed history', () => {
  it('counts what the phone had not read, although it sits below the read cursor', async () => {
    expect(await setup([message(3), message(4, unread), message(5, unread)], 9)).toEqual([4, 5, 9]);
  });

  it('does not count what the phone had read, although it sits after the read cursor', async () => {
    expect(await setup([message(3), message(4), message(5, unread)], 2)).toEqual([5, 9]);
  });
});
