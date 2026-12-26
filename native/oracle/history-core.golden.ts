/** The history export the current app writes, for `crates/core` to replay. Made-up data only. */
import { test } from 'vitest';
import {
  directConversationId,
  groupConversationId,
  messageId,
  type Contact,
  type Conversation,
  type Message,
} from '@/core/domain';
import { MemoryMessageRepository } from '@/core/persistence';
import { exportHistory } from '@/core/services/historyExport';
import { createStores } from '@/core/stores';
import { golden, Random } from './golden';

const TEXTS = [
  ...['', 'hi', 'two\nlines', 'a "quote" \\ back', 'tab\there', '\u0001\u001f\u007f'],
  ...['Zo\u00eb 👍', '\u2028\u2029\u0085', '\b\f\r', '</script>', '\ufffc @', 'é\u3000x'],
];

const maybe = <T extends object>(random: Random, value: T): T | Record<string, never> =>
  random.chance(0.4) ? value : {};

test('history export', async () => {
  const random = new Random(91);
  const text = () => random.pick(TEXTS);
  const file = () => ({
    id: 'att-1',
    contentType: random.pick(['image/png', 'audio/aac']),
    ...maybe(random, { fileName: text() }),
    ...maybe(random, { size: random.int(0, 9_000_000) }),
    ...maybe(random, { url: 'data:image/png;base64,AAAA', digest: 'D', clientUuid: 'U' }),
  });
  const ranges = () =>
    random.list(0, 2, () =>
      random.chance(0.5)
        ? { start: random.int(0, 4), length: random.int(0, 4), style: 'bold' as const }
        : { start: random.int(0, 4), length: 1, mentionId: 'ana' },
    );
  const message = (conversationId: Conversation['id'], sentAt: number): Message => {
    const authorId = random.pick(['ana', 'bo', 'me']);
    return {
      id: messageId(authorId, sentAt),
      conversationId,
      authorId,
      sentAt,
      receivedAt: sentAt + random.int(0, 9),
      body: text(),
      ranges: ranges(),
      attachments: random.chance(0.3) ? random.list(1, 2, file) : [],
      reactions: random.list(0, 2, () => ({ emoji: '👍', authorId: 'bo', at: 7 })),
      status: random.pick(['sent', 'delivered', 'read', 'failed'] as const),
      kind: random.pick(['normal', 'system'] as const),
      ...maybe(random, { edits: random.int(0, 3) }),
      ...maybe(random, { editedAt: 12 }),
      ...maybe(random, { deleted: true }),
      ...maybe(random, { deletedBy: 'ana' }),
      ...maybe(random, { systemText: text() }),
      ...maybe(random, { pinned: random.chance(0.5) }),
      ...maybe(random, { viewOnce: true }),
      ...maybe(random, {
        poll: {
          question: text(),
          options: [text(), 'b'],
          allowMultiple: random.chance(0.5),
          ...maybe(random, { ended: true, endedAt: 5 }),
          votes: random.list(0, 2, () => ({
            voterId: 'bo',
            optionIndexes: random.list(0, 2, () => random.int(0, 1)),
            voteCount: 1,
            at: 3,
          })),
        },
      }),
      ...maybe(random, {
        quote: {
          authorId: 'bo',
          sentAt: 1,
          text: text(),
          ...maybe(random, { ranges: ranges() }),
          ...maybe(random, {
            attachments: random.list(0, 2, () => ({
              contentType: 'image/gif',
              ...maybe(random, { fileName: text() }),
            })),
          }),
        },
      }),
      ...maybe(random, {
        previews: random.list(0, 2, () => ({
          url: 'https://x.invalid/page',
          ...maybe(random, { title: text() }),
          ...maybe(random, { description: text() }),
          ...maybe(random, { image: file() }),
        })),
      }),
      ...maybe(random, {
        sticker: {
          packId: 'aa',
          stickerId: random.int(0, 9),
          ...maybe(random, { emoji: '🎉' }),
          ...maybe(random, { url: 'blob:x' }),
        },
      }),
      ...(random.chance(0.08) ? { expiresAt: 99 } : {}),
      ...(random.chance(0.08) ? { expiresAfterReadMs: 3_600_000 } : {}),
      ...maybe(random, { historyCursor: 'CURSOR', nonce: 'N', sendStarted: true }),
    };
  };
  const person = (id: string): Contact => ({
    id,
    name: text(),
    color: '#000000',
    ...maybe(random, { number: random.pick(['', '+15550100']) }),
  });
  const cases = Array.from({ length: 30 }, () => {
    let sentAt = 0;
    const chats = [
      directConversationId('ana'),
      groupConversationId('g1'),
      groupConversationId('g2'),
    ]
      .filter(() => random.chance(0.6))
      .map((id) => ({
        conversation: {
          id,
          kind: id.startsWith('dm:') ? ('direct' as const) : ('group' as const),
          title: text(),
          memberIds: [],
          adminIds: [],
          expireTimerSec: 0,
          lastActivityAt: 0,
        },
        messages: random.list(0, 4, () => message(id, ++sentAt)),
      }));
    return {
      now: random.pick([0, 1_000, 1_790_782_200_007, 1_709_251_199_999]),
      me: random.chance(0.8) ? { ...person('me'), isSelf: true } : null,
      contacts: ['ana', 'bo'].filter(() => random.chance(0.6)).map(person),
      chats,
    };
  });
  const answers = new Map<unknown, string>();
  for (const it of cases) {
    const stores = createStores();
    const repository = new MemoryMessageRepository();
    if (it.me) stores.session.getState().setSelf(it.me);
    stores.contacts.getState().upsertMany(it.contacts);
    stores.conversations.getState().upsertMany(it.chats.map((c) => c.conversation));
    for (const chat of it.chats)
      await repository.upsertMany(structuredClone(chat.messages), {
        backfill: false,
        merge: (a) => a,
      });
    const data = await exportHistory(repository, stores, new Date(it.now));
    answers.set(it, JSON.stringify(data, null, 2));
  }
  golden('core', 'history_export', cases, (it) => answers.get(it));
});
