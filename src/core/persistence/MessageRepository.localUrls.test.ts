import 'fake-indexeddb/auto';
import { describe, expect, it } from 'vitest';
import { mergeDuplicate, pendingMessageId } from '@/core/domain';
import { conversationIdFor, makeMessage } from '@/core/domain/testing';
import { IdbMessageRepository } from './IdbMessageRepository';
import { MemoryMessageRepository } from './MemoryMessageRepository';
import type { MessageRepository } from './MessageRepository';

const id = conversationIdFor('a');
let dbCounter = 0;

/** Each implementation, and how a "restart" gets a repository over the same storage. */
const implementations: [
  string,
  () => Promise<{ repo: MessageRepository; restart: () => Promise<MessageRepository> }>,
][] = [
  [
    'memory',
    () => {
      const repo = new MemoryMessageRepository();
      return Promise.resolve({ repo, restart: () => Promise.resolve(repo) });
    },
  ],
  [
    'indexeddb',
    async () => {
      const name = `snowdrop-local-urls-${++dbCounter}`;
      const repo = await IdbMessageRepository.open(name);
      return {
        repo,
        restart: async () => {
          repo.close();
          return IdbMessageRepository.open(name);
        },
      };
    },
  ],
];

describe.each(implementations)('local object URLs (%s)', (_name, create) => {
  it('never stores a blob: URL on a message, its link preview picture or a pending row', async () => {
    const { repo, restart } = await create();
    const sent = makeMessage({
      conversationId: id,
      attachments: [
        { id: 'a', contentType: 'audio/mpeg', url: 'blob:http://x/1' },
        { id: 'b', contentType: 'image/png', url: 'data:image/png;base64,AA==' },
      ],
      previews: [
        { url: 'https://e.com', image: { id: 'p', contentType: 'image/png', url: 'blob:2' } },
      ],
    });
    await repo.upsert(sent, mergeDuplicate);
    const pending = { ...makeMessage({ id: pendingMessageId('n1'), conversationId: id }) };
    await repo.stageOutgoing(
      { ...pending, attachments: [{ id: 'n1-0', contentType: 'audio/mpeg', url: 'blob:3' }] },
      {
        nonce: 'n1',
        createdAt: 1,
        input: {
          conversationId: id,
          body: '',
          ranges: [],
          attachments: [
            {
              fileName: 'a.mp3',
              contentType: 'audio/mpeg',
              data: new Blob(['abc']),
              previewUrl: 'blob:3',
            },
          ],
          preview: {
            url: 'https://e.com',
            title: 't',
            image: { contentType: 'image/png', data: new Blob(['x']), previewUrl: 'blob:4' },
          },
        },
      },
    );

    const fresh = await restart();
    const stored = await fresh.get(sent.id);
    expect(stored?.attachments.map((a) => a.url)).toEqual([
      undefined,
      'data:image/png;base64,AA==',
    ]);
    expect(stored?.previews?.[0]?.image?.url).toBeUndefined();
    expect((await fresh.get(pendingMessageId('n1')))?.attachments[0]?.url).toBeUndefined();
    const [entry] = await fresh.listOutbox();
    expect(entry?.input.attachments?.[0]?.previewUrl).toBeUndefined();
    expect(entry?.input.attachments?.[0]?.data.size).toBe(3);
    expect(entry?.input.preview?.image?.previewUrl).toBeUndefined();
  });

  it('keeps the only copy of a sent voice note through "free up space", which takes photos only', async () => {
    const { repo, restart } = await create();
    const sent = makeMessage({
      conversationId: id,
      sentAt: 5,
      attachments: [
        { id: 'v', contentType: 'audio/mpeg', original: true },
        { id: 'p', contentType: 'image/png', original: true, url: 'data:image/png;base64,AA==' },
      ],
    });
    await repo.commitOutgoing('n9', sent, mergeDuplicate, [
      { id: 'v', data: new Blob(['voice']) },
      { id: 'p', data: new Blob(['photo!']) },
    ]);
    expect((await repo.sentOriginalsUsage({ olderThan: Infinity })).photos).toBe(1);
    await repo.dropSentOriginals({ olderThan: Infinity });
    const fresh = await restart();
    expect(await fresh.readSentMedia('v', 'audio/mpeg')).toBeDefined();
    expect((await fresh.readSentMedia('v', 'audio/mpeg'))?.size).toBe(5);
    expect(await fresh.readSentMedia('p', 'image/png')).toBeUndefined();
    const stored = await fresh.get(sent.id);
    expect(stored?.attachments.map((a) => a.original)).toEqual([true, undefined]);
  });
});
