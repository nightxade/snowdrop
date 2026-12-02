/**
 * Which attachment ids a stored message still shows: the check that keeps the backend from
 * dropping a file that a second message (a forward that reused an upload) still needs.
 */
import 'fake-indexeddb/auto';
import { afterEach, describe, expect, it } from 'vitest';
import type { Attachment, Message } from '@/core/domain';
import { conversationIdFor, makeMessage } from '@/core/domain/testing';
import { webCryptoCipher } from './crypto';
import { IdbMessageRepository } from './IdbMessageRepository';
import { MemoryMessageRepository } from './MemoryMessageRepository';
import type { MessageRepository } from './MessageRepository';

const a = conversationIdFor('a');
const b = conversationIdFor('b');
const att = (id: string): Attachment => ({ id, contentType: 'image/png' });

const incoming = (partial: Partial<Message>): Message => {
  const { seq: _seq, ...m } = makeMessage(partial);
  return m;
};

let counter = 0;
type Repo = MessageRepository & { close?: () => void };
const implementations: [string, () => Promise<Repo>][] = [
  ['memory', () => Promise.resolve(new MemoryMessageRepository())],
  [
    'indexeddb+webCryptoCipher',
    async () =>
      IdbMessageRepository.open(
        `snowdrop-in-use-${++counter}`,
        await webCryptoCipher(crypto.getRandomValues(new Uint8Array(32))),
      ),
  ],
];

const open: Repo[] = [];
afterEach(() => {
  for (const repo of open.splice(0)) repo.close?.();
});

describe.each(implementations)('MessageRepository.attachmentsInUse (%s)', (_name, create) => {
  async function seeded(): Promise<Repo> {
    const repo = await create();
    open.push(repo);
    await repo.upsertMany(
      [
        incoming({ conversationId: a, sentAt: 1, attachments: [att('one.png'), att('two.png')] }),
        incoming({ conversationId: b, sentAt: 2, attachments: [att('two.png')] }),
        incoming({
          conversationId: a,
          sentAt: 3,
          previews: [{ url: 'https://example.com', image: att('preview.png') }],
          customEmoji: [{ name: 'party', attachment: att('emoji.png') }],
          sticker: { packId: 'ab', stickerId: 1, backupAttachment: att('sticker.png') },
          unshownAttachmentIds: ['thumb.png', 'avatar.png'],
        }),
      ],
      { backfill: false, merge: (existing) => existing },
    );
    return repo;
  }

  it('finds the ids any stored message shows, in any conversation', async () => {
    const repo = await seeded();
    const used = await repo.attachmentsInUse(
      new Set([
        'one.png',
        'two.png',
        'preview.png',
        'emoji.png',
        'sticker.png',
        'thumb.png',
        'avatar.png',
        'nobody.png',
      ]),
    );
    expect([...used].sort()).toEqual(
      [
        'avatar.png',
        'emoji.png',
        'one.png',
        'preview.png',
        'sticker.png',
        'thumb.png',
        'two.png',
      ].sort(),
    );
  });

  it('stops counting an id once the last message showing it is deleted', async () => {
    const repo = await seeded();
    const [first] = await repo.page(a, { limit: 1, after: 0 });
    await repo.delete(first!.id);
    const used = await repo.attachmentsInUse(new Set(['one.png', 'two.png']));
    expect([...used]).toEqual(['two.png']);
  });

  it('answers an empty question without reading anything', async () => {
    const repo = await seeded();
    expect((await repo.attachmentsInUse(new Set())).size).toBe(0);
  });

  it('can be abandoned', async () => {
    const repo = await seeded();
    const controller = new AbortController();
    controller.abort(new Error('stop'));
    if (_name === 'memory') return;
    await expect(repo.attachmentsInUse(new Set(['x']), controller.signal)).rejects.toThrow('stop');
  });
});
