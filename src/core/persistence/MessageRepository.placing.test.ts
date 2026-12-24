/** Backfill that belongs between what is stored (`place`), in both repositories. */
import 'fake-indexeddb/auto';
import { describe, expect, it } from 'vitest';
import type { ConversationId, Message } from '@/core/domain';
import { directConversationId, messageId } from '@/core/domain';
import { makeMessage } from '@/core/domain/testing';
import { webCryptoCipher } from './crypto';
import { IdbMessageRepository } from './IdbMessageRepository';
import { MemoryMessageRepository } from './MemoryMessageRepository';
import type { MessageRepository } from './MessageRepository';

const CHAT = directConversationId('peer');
/** As a backend delivers it: no seq yet. */
const at = (sentAt: number): Message => {
  const { seq: _seq, ...m } = makeMessage({
    id: messageId('peer', sentAt),
    conversationId: CHAT,
    sentAt,
  });
  return m;
};
const keep = (existing: Message) => existing;

async function sentAts(repository: MessageRepository, conversationId: ConversationId = CHAT) {
  return (await repository.page(conversationId, { limit: 1000 })).map((m) => m.sentAt);
}

let db = 0;
const openEncrypted = async (): Promise<MessageRepository> =>
  IdbMessageRepository.open(
    `snowdrop-placing-${++db}`,
    await webCryptoCipher(crypto.getRandomValues(new Uint8Array(32))),
  );

const range = (from: number, to: number) =>
  Array.from({ length: to - from + 1 }, (_, i) => from + i);

describe.each([
  ['memory', () => Promise.resolve(new MemoryMessageRepository() as MessageRepository)],
  ['indexeddb', openEncrypted],
])('%s repository, placing backfill', (_, open) => {
  async function stored(...times: number[]) {
    const repository = await open();
    await repository.upsertMany(times.map(at), { backfill: false, merge: keep });
    return repository;
  }
  const backfill = (repository: MessageRepository, times: number[], placed: number[] = []) =>
    repository.upsertMany(times.map(at), {
      backfill: true,
      merge: keep,
      place: (messages) => placed.push(...messages.map((m) => m.sentAt)),
    });

  it('puts the gap between what was stored and what came in since, page by page, newest first', async () => {
    const repository = await stored(1, 2, 3, 4, 30, 31);
    const placed: number[] = [];
    await backfill(repository, range(20, 25), placed);
    await backfill(repository, range(10, 19), placed);
    await backfill(repository, [2, 3, 4, ...range(5, 9)], placed);
    expect(await sentAts(repository)).toEqual([...range(1, 25), 30, 31]);
    expect(placed.sort((a, b) => a - b)).toEqual(range(5, 25));
  });

  it('keeps the seqs stored messages have', async () => {
    const repository = await stored(1, 2, 9);
    const before = (await repository.page(CHAT, { limit: 10 })).map((m) => m.seq);
    await backfill(repository, [5]);
    const after = await repository.page(CHAT, { limit: 10 });
    expect([after[0]!.seq, after[1]!.seq, after[3]!.seq]).toEqual(before);
  });

  it('numbers what is older than everything stored below it, and later messages above', async () => {
    const repository = await stored(10, 11);
    const placed: number[] = [];
    await backfill(repository, [1, 2, 12], placed);
    await repository.upsertMany([at(13)], { backfill: false, merge: keep });
    expect(await sentAts(repository)).toEqual([1, 2, 10, 11, 12, 13]);
    expect(placed).toEqual([12]);
  });

  it('does not let one wrong clock pull others out of place', async () => {
    const repository = await stored(1, 2, 3, 999, 4, 30);
    await backfill(repository, [20]);
    expect(await sentAts(repository)).toEqual([1, 2, 3, 999, 4, 20, 30]);
  });

  it('without `place` numbers everything below, as before', async () => {
    const repository = await stored(1, 2);
    await repository.upsertMany([at(5)], { backfill: true, merge: keep });
    expect(await sentAts(repository)).toEqual([5, 1, 2]);
  });
});
