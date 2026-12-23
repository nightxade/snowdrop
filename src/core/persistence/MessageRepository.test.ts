import 'fake-indexeddb/auto';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { mergeDuplicate, messageId, pendingMessageId, type Message } from '@/core/domain';
import { conversationIdFor, makeMessage } from '@/core/domain/testing';
import { webCryptoCipher } from './crypto';
import { IdbMessageRepository } from './IdbMessageRepository';
import { MemoryMessageRepository } from './MemoryMessageRepository';
import type { MessageRepository } from './MessageRepository';

const randomKey = (): Uint8Array => crypto.getRandomValues(new Uint8Array(32));

const a = conversationIdFor('a');
const b = conversationIdFor('b');

/** Messages as a backend delivers them: no seq yet. */
const incoming = (partial: Partial<Message>): Message => {
  const { seq: _seq, ...m } = makeMessage(partial);
  return partial.seq === undefined ? m : { ...m, seq: partial.seq };
};

let dbCounter = 0;
const implementations: [string, () => Promise<MessageRepository & { close?: () => void }>][] = [
  ['memory', () => Promise.resolve(new MemoryMessageRepository())],
  ['indexeddb', () => IdbMessageRepository.open(`snowdrop-test-${++dbCounter}`)],
  [
    'indexeddb+webCryptoCipher',
    async () =>
      IdbMessageRepository.open(`snowdrop-test-${++dbCounter}`, await webCryptoCipher(randomKey())),
  ],
];

describe.each(implementations)('MessageRepository (%s)', (_name, create) => {
  let repo: MessageRepository & { close?: () => void };

  it('finds only imported timers whose local deadline is still unknown', async () => {
    const pending = incoming({
      conversationId: a,
      authorId: 'timer',
      sentAt: 1,
      historyCursor: 'snapshot:3',
      expiresAfterReadMs: 5000,
    });
    const started = { ...pending, id: messageId('timer', 2), sentAt: 2, expiresAt: 6000 };
    await repo.upsertMany([pending, started], { backfill: false, merge: mergeDuplicate });
    expect((await repo.pendingHistoryTimers()).map((message) => message.id)).toEqual([pending.id]);
  });

  beforeEach(async () => {
    repo = await create();
    const msgs = [];
    for (let i = 1; i <= 30; i++) {
      msgs.push(
        incoming({
          conversationId: a,
          authorId: i % 2 ? 'x' : 'y',
          sentAt: i * 1000,
          body: `a${i}`,
        }),
      );
    }
    await repo.upsertMany(msgs, { backfill: false, merge: mergeDuplicate });
    await repo.upsert(
      incoming({ conversationId: b, authorId: 'x', sentAt: 15_500, body: 'b1' }),
      mergeDuplicate,
    );
  });

  afterEach(() => {
    repo.close?.();
  });

  it('stores a poll with its votes, and an unsent poll in the outbox, through a reload of the row', async () => {
    const poll = {
      question: 'Where to eat?',
      options: ['Pizza', 'Ramen'],
      allowMultiple: true,
      ended: true,
      votes: [{ voterId: 'x', optionIndexes: [0, 1], voteCount: 2, at: 5 }],
    };
    await repo.upsert(
      incoming({ conversationId: a, authorId: 'p', sentAt: 99, poll }),
      mergeDuplicate,
    );
    expect((await repo.get(messageId('p', 99)))?.poll).toEqual(poll);
    // A vote applied later is kept when the same poll is delivered again.
    await repo.update(messageId('p', 99), (m) => ({
      ...m,
      poll: {
        ...poll,
        votes: [...poll.votes, { voterId: 'y', optionIndexes: [1], voteCount: 1, at: 6 }],
      },
    }));
    const { message } = await repo.upsert(
      incoming({
        conversationId: a,
        authorId: 'p',
        sentAt: 99,
        poll: { ...poll, ended: false, votes: [] },
      }),
      mergeDuplicate,
    );
    expect(message.poll?.votes.map((v) => v.voterId)).toEqual(['x', 'y']);
    expect(message.poll?.ended).toBe(true);

    const input = {
      conversationId: a,
      body: '',
      ranges: [],
      poll: { question: 'Q?', options: ['a', 'b'], allowMultiple: false },
    };
    await repo.putOutbox({ nonce: 'poll-nonce', input, createdAt: 7 });
    expect((await repo.listOutbox()).find((e) => e.nonce === 'poll-nonce')?.input.poll).toEqual(
      input.poll,
    );
  });

  it('assigns increasing seqs in arrival order', async () => {
    const page = await repo.page(a, { limit: 30 });
    expect(page.map((m) => m.seq)).toEqual(Array.from({ length: 30 }, (_, i) => i + 1));
    expect((await repo.get(messageId('x', 15_500)))?.seq).toBe(31);
  });

  it('orders by arrival, not by the sender clock', async () => {
    // A skewed sender: timestamp far in the past, but it arrived last.
    await repo.upsert(
      incoming({ conversationId: a, authorId: 'z', sentAt: 5, body: 'late' }),
      mergeDuplicate,
    );
    expect((await repo.latest(a))?.body).toBe('late');
  });

  it('pages before/after seq bounds in ascending order', async () => {
    expect((await repo.page(a, { limit: 5 })).map((m) => m.body)).toEqual([
      'a26',
      'a27',
      'a28',
      'a29',
      'a30',
    ]);
    expect((await repo.page(a, { limit: 5, before: 26 })).map((m) => m.body)).toEqual([
      'a21',
      'a22',
      'a23',
      'a24',
      'a25',
    ]);
    expect((await repo.page(a, { limit: 5, before: 3 })).map((m) => m.body)).toEqual(['a1', 'a2']);
    expect((await repo.page(a, { limit: 3, after: 10 })).map((m) => m.body)).toEqual([
      'a11',
      'a12',
      'a13',
    ]);
    expect((await repo.page(a, { limit: 3, after: 29 })).map((m) => m.body)).toEqual(['a30']);
    expect((await repo.page(b, { limit: 10 })).map((m) => m.body)).toEqual(['b1']);
  });

  it('backfills older history below existing seqs', async () => {
    const older = [
      incoming({ conversationId: a, authorId: 'x', sentAt: 1, body: 'old1' }),
      incoming({ conversationId: a, authorId: 'x', sentAt: 2, body: 'old2' }),
    ];
    await repo.upsertMany(older, { backfill: true, merge: mergeDuplicate });
    const first = await repo.page(a, { limit: 3, after: -Infinity });
    expect(first.map((m) => m.body)).toEqual(['old1', 'old2', 'a1']);
    // Later appends still go on top.
    await repo.upsert(
      incoming({ conversationId: a, authorId: 'x', sentAt: 99_000, body: 'new' }),
      mergeDuplicate,
    );
    expect((await repo.latest(a))?.body).toBe('new');
  });

  it('merges duplicates, keeping later events and the original seq', async () => {
    const id = messageId('x', 1000);
    await repo.update(id, (m) => ({ ...m, reactions: [{ emoji: '👍', authorId: 'y', at: 1 }] }));
    const result = await repo.upsert(
      incoming({ conversationId: a, authorId: 'x', sentAt: 1000, body: 'a1' }),
      mergeDuplicate,
    );
    expect(result.created).toBe(false);
    expect(result.message.reactions).toHaveLength(1);
    expect(result.message.seq).toBe(1);
    expect(await repo.count(a)).toBe(30);
  });

  it('honours reserved seqs and keeps seq on update', async () => {
    const seq = await repo.allocateSeq();
    expect(seq).toBe(32);
    await repo.upsert(
      incoming({ conversationId: a, authorId: 'me', sentAt: 1, body: 'reserved', seq }),
      mergeDuplicate,
    );
    expect((await repo.latest(a))?.body).toBe('reserved');
    const updated = await repo.update(messageId('me', 1), (m) => ({
      ...m,
      body: 'edited',
      seq: 999,
    }));
    expect(updated?.seq).toBe(32);
    expect(await repo.update(messageId('x', 999), (m) => m)).toBeUndefined();
  });

  it('lists messages after a cursor, counts and deletes', async () => {
    expect((await repo.listAfter(a, 28)).map((m) => m.body)).toEqual(['a29', 'a30']);
    expect(await repo.count(a)).toBe(30);
    await repo.delete(messageId('x', 1000));
    expect(await repo.count(a)).toBe(29);
  });

  it('searches bodies, newest first, optionally per conversation', async () => {
    await repo.upsert(
      incoming({ conversationId: b, authorId: 'y', sentAt: 77, body: 'Lunch at noon?' }),
      mergeDuplicate,
    );
    await repo.upsert(
      incoming({ conversationId: a, authorId: 'y', sentAt: 78, body: 'lunch was great' }),
      mergeDuplicate,
    );
    expect((await repo.search('LUNCH', { limit: 10 })).map((m) => m.body)).toEqual([
      'lunch was great',
      'Lunch at noon?',
    ]);
    expect((await repo.search('lunch noon', { limit: 10 })).map((m) => m.body)).toEqual([
      'Lunch at noon?',
    ]);
    expect(
      (await repo.search('lunch', { conversationId: b, limit: 10 })).map((m) => m.body),
    ).toEqual(['Lunch at noon?']);
    expect(await repo.search('  ', { limit: 10 })).toEqual([]);
  });

  // Seeds 1300 rows (more than one search slice), which can pass the default 5s
  // timeout on a loaded machine.
  it(
    'searches every conversation, newest first, up to the limit',
    { timeout: 30_000 },
    async () => {
      const c = conversationIdFor('c');
      const batch: Message[] = [];
      for (let i = 0; i < 1300; i++) {
        batch.push(
          incoming({
            conversationId: [a, b, c][i % 3] as Message['conversationId'],
            authorId: 'z',
            sentAt: 100_000 + i,
            body: i % 100 === 0 ? `needle ${i}` : `filler ${i}`,
          }),
        );
      }
      await repo.upsertMany(batch, { backfill: false, merge: mergeDuplicate });
      const all = await repo.search('needle', { limit: 100 });
      expect(all.map((m) => m.body)).toEqual(
        [1200, 1100, 1000, 900, 800, 700, 600, 500, 400, 300, 200, 100, 0].map(
          (i) => `needle ${i}`,
        ),
      );
      expect((await repo.search('needle', { limit: 3 })).map((m) => m.body)).toEqual([
        'needle 1200',
        'needle 1100',
        'needle 1000',
      ]);
      expect(
        (await repo.search('needle', { conversationId: b, limit: 100 })).map((m) => m.body),
      ).toEqual(['needle 1000', 'needle 700', 'needle 400', 'needle 100']);
      expect(await repo.search('needle', { limit: 0 })).toEqual([]);
    },
  );

  it('finds a message by the name of someone it mentions, as displayed', async () => {
    await repo.upsert(
      incoming({
        conversationId: a,
        authorId: 'y',
        sentAt: 80,
        body: 'hey \ufffc about lunchtime',
        ranges: [{ start: 4, length: 1, mentionId: 'jun' }],
      }),
      mergeDuplicate,
    );
    const nameFor = (id: string) => (id === 'jun' ? 'Juniper Hale' : id);
    for (const query of ['juniper', '@Juniper', 'hale lunchtime', '@juniper hale']) {
      expect((await repo.search(query, { limit: 5, nameFor })).map((m) => m.sentAt)).toEqual([80]);
      expect(
        (await repo.search(query, { conversationId: a, limit: 5, nameFor })).map((m) => m.sentAt),
      ).toEqual([80]);
    }
    // Without a name for the mention, only the rest of the text is there to find.
    expect(await repo.search('juniper', { limit: 5 })).toEqual([]);
    expect((await repo.search('lunchtime', { limit: 5 })).map((m) => m.sentAt)).toEqual([80]);
  });

  it('ignores case, diacritics and the composed or decomposed form', async () => {
    await repo.upsert(
      incoming({
        conversationId: a,
        authorId: 'y',
        sentAt: 81,
        body: 'Caf\u00e9 and r\u00e9sum\u00e9',
      }),
      mergeDuplicate,
    );
    await repo.upsert(
      incoming({
        conversationId: b,
        authorId: 'y',
        sentAt: 82,
        body: 'cafe\u0301 with re\u0301sume\u0301',
      }),
      mergeDuplicate,
    );
    for (const query of ['cafe', 'CAF\u00c9', 'caf\u0065\u0301', 'resume', 'r\u00e9sum\u00e9']) {
      expect((await repo.search(query, { limit: 5 })).map((m) => m.sentAt)).toEqual([82, 81]);
    }
    expect(await repo.search('caff', { limit: 5 })).toEqual([]);
  });

  it('orders matches across conversations by the time sent, not by arrival', async () => {
    // Arrives last, was sent first: imported history, a message delivered late.
    await repo.upsert(
      incoming({
        conversationId: a,
        authorId: 'y',
        sentAt: 500,
        body: 'late arrival of old needle',
      }),
      mergeDuplicate,
    );
    await repo.upsert(
      incoming({ conversationId: b, authorId: 'y', sentAt: 900, body: 'recent needle' }),
      mergeDuplicate,
    );
    await repo.upsert(
      incoming({
        conversationId: a,
        authorId: 'y',
        sentAt: 100,
        body: 'later arrival of older needle',
      }),
      mergeDuplicate,
    );
    expect((await repo.search('needle', { limit: 10 })).map((m) => m.sentAt)).toEqual([
      900, 500, 100,
    ]);
    // The limit keeps the most recent matches, whatever order they arrived in.
    expect((await repo.search('needle', { limit: 2 })).map((m) => m.sentAt)).toEqual([900, 500]);
  });

  it("matches a poll's question, not its options", async () => {
    const poll = {
      question: 'Where shall we eat?',
      options: ['Pizzeria', 'Noodles'],
      allowMultiple: false,
      votes: [],
    };
    await repo.upsert(
      incoming({ conversationId: b, authorId: 'y', sentAt: 79, body: '', poll }),
      mergeDuplicate,
    );
    expect((await repo.search('eat', { limit: 5 })).map((m) => m.poll?.question)).toEqual([
      'Where shall we eat?',
    ]);
    expect(await repo.search('pizzeria', { limit: 5 })).toEqual([]);
  });

  it('rejects when its signal is already aborted', async () => {
    const controller = new AbortController();
    controller.abort();
    await expect(repo.search('a1', { limit: 5, signal: controller.signal })).rejects.toBeDefined();
  });

  it('finds mentions of a contact, newest first', async () => {
    const mention = (sentAt: number) =>
      incoming({
        conversationId: a,
        authorId: 'y',
        sentAt,
        body: '￼',
        ranges: [{ start: 0, length: 1, mentionId: 'me' }],
      });
    await repo.upsert(mention(500_000), mergeDuplicate);
    await repo.upsert(mention(600_000), mergeDuplicate);
    const found = await repo.mentions('me', { limit: 10 });
    expect(found.map((m) => m.sentAt)).toEqual([600_000, 500_000]);
    expect(found[0]).not.toHaveProperty('mentionIds');
    expect(await repo.mentions('me', { limit: 10, before: found[0]!.seq! })).toHaveLength(1);
  });

  it('lists expired messages', async () => {
    await repo.update(messageId('x', 1000), (m) => ({ ...m, expiresAt: 5_000 }));
    await repo.update(messageId('y', 2000), (m) => ({ ...m, expiresAt: 9_000 }));
    expect((await repo.expired(6_000, 10)).map((m) => m.body)).toEqual(['a1']);
  });

  it('lists expired messages soonest first, whatever order they were stored in', async () => {
    const c = conversationIdFor('expiry-order');
    for (const [sentAt, expiresAt] of [
      [1, 300],
      [2, 100],
      [3, 200],
    ] as const) {
      await repo.upsert(
        incoming({ conversationId: c, authorId: 'e', sentAt, expiresAt }),
        mergeDuplicate,
      );
    }
    expect((await repo.expired(1_000, 2)).map((m) => m.expiresAt)).toEqual([100, 200]);
  });

  it('lists imported timers oldest first, by seq', async () => {
    const c = conversationIdFor('timer-order');
    const timer = (sentAt: number, seq: number) =>
      incoming({
        conversationId: c,
        authorId: 'timer',
        sentAt,
        seq,
        historyCursor: 'snapshot:1',
        expiresAfterReadMs: 5000,
      });
    await repo.upsert(timer(1, 5_000), mergeDuplicate);
    await repo.upsert(timer(2, 4_000), mergeDuplicate);
    expect((await repo.pendingHistoryTimers()).map((m) => m.seq)).toEqual([4_000, 5_000]);
  });

  it('moves a message to the conversation its update names', async () => {
    const target = conversationIdFor('moved-to');
    await repo.upsertMany(
      [
        incoming({ conversationId: target, authorId: 'm', sentAt: 1, body: 't1' }),
        incoming({ conversationId: target, authorId: 'm', sentAt: 2, body: 't2' }),
      ],
      { backfill: false, merge: mergeDuplicate },
    );
    const before = await repo.count(a);
    const moved = await repo.update(messageId('x', 1000), (m) => ({
      ...m,
      conversationId: target,
    }));
    expect(moved?.conversationId).toBe(target);
    expect(await repo.count(a)).toBe(before - 1);
    expect(await repo.count(target)).toBe(3);
    const bodies = (await repo.page(target, { limit: 10 })).map((m) => m.body);
    expect(bodies).toHaveLength(3);
    expect(bodies).toEqual(expect.arrayContaining(['t1', 't2', 'a1']));
    expect((await repo.page(a, { limit: 100 })).map((m) => m.body)).not.toContain('a1');
  });

  it('counts a duplicate id in one backfill batch once when numbering', async () => {
    const c = conversationIdFor('dup-backfill');
    const one = incoming({ conversationId: c, authorId: 'd', sentAt: 1, body: 'one' });
    const two = incoming({ conversationId: c, authorId: 'd', sentAt: 2, body: 'two' });
    const lowest = (await repo.get(messageId('x', 1000)))?.seq ?? 0;
    const out = await repo.upsertMany([one, one, two], { backfill: true, merge: mergeDuplicate });
    // Two distinct new messages: numbered just below the lowest seq, with no gap.
    expect(out.map((m) => m.seq)).toEqual([lowest - 2, lowest - 2, lowest - 1]);
  });

  it('reports the earliest expiry of any stored message', async () => {
    expect(await repo.nextExpiry()).toBeUndefined();
    await repo.update(messageId('y', 2000), (m) => ({ ...m, expiresAt: 9_000 }));
    await repo.update(messageId('x', 1000), (m) => ({ ...m, expiresAt: 5_000 }));
    expect(await repo.nextExpiry()).toBe(5_000);
  });

  it('stages, commits and discards outgoing messages atomically', async () => {
    const input = { conversationId: a, body: 'hi', ranges: [] };
    const seq = await repo.allocateSeq();
    const pending = incoming({
      conversationId: a,
      authorId: 'me',
      sentAt: 5,
      id: pendingMessageId('n1'),
      nonce: 'n1',
      seq,
    });
    await repo.stageOutgoing(pending, { nonce: 'n1', input, createdAt: 1 });
    expect(await repo.get(pendingMessageId('n1'))).toBeDefined();
    expect(await repo.listOutbox()).toHaveLength(1);

    const final = incoming({
      conversationId: a,
      authorId: 'me',
      sentAt: 777,
      nonce: 'n1',
      seq,
      status: 'sent',
    });
    const { message } = await repo.commitOutgoing('n1', final, mergeDuplicate);
    expect(message).toMatchObject({ id: messageId('me', 777), seq });
    expect(await repo.get(pendingMessageId('n1'))).toBeUndefined();
    expect(await repo.listOutbox()).toEqual([]);
    expect((await repo.latest(a))?.id).toBe(messageId('me', 777));

    await repo.stageOutgoing(
      { ...pending, id: pendingMessageId('n2'), nonce: 'n2' },
      { nonce: 'n2', input, createdAt: 2 },
    );
    await repo.discardOutgoing('n2');
    expect(await repo.get(pendingMessageId('n2'))).toBeUndefined();
    expect(await repo.listOutbox()).toEqual([]);
  });

  it('(regression) serialises concurrent mutations: unique seqs, no lost updates', async () => {
    const concurrent = conversationIdFor('concurrent');
    const base = incoming({ conversationId: concurrent, authorId: 'x', sentAt: 1, body: 'base' });
    await repo.upsert(base, mergeDuplicate);

    const input = { conversationId: concurrent, body: 'hi', ranges: [] };
    const nonce = 'race-1';
    const pendingSeq = await repo.allocateSeq();
    const pending = incoming({
      conversationId: concurrent,
      authorId: 'me',
      sentAt: 50,
      id: pendingMessageId(nonce),
      nonce,
      seq: pendingSeq,
    });
    await repo.stageOutgoing(pending, { nonce, input, createdAt: 1 });

    const fresh1 = incoming({
      conversationId: concurrent,
      authorId: 'x',
      sentAt: 2,
      body: 'fresh1',
    });
    const fresh2 = incoming({
      conversationId: concurrent,
      authorId: 'x',
      sentAt: 3,
      body: 'fresh2',
    });
    const final = incoming({
      conversationId: concurrent,
      authorId: 'me',
      sentAt: 777,
      nonce,
      status: 'sent',
    });

    // Fired together, not awaited one at a time: two upserts of brand-new
    // rows, a commitOutgoing allocating its own seq, and an update racing
    // all three for the *same* existing row (`base`). Without serialising
    // repository mutations, the read-then-write seq allocations can collide
    // and the reaction below can be overwritten by one of the other writes.
    const [r1, r2, commitResult, updated] = await Promise.all([
      repo.upsert(fresh1, mergeDuplicate),
      repo.upsert(fresh2, mergeDuplicate),
      repo.commitOutgoing(nonce, final, mergeDuplicate),
      repo.update(base.id, (m) => ({
        ...m,
        reactions: [{ emoji: '🔥', authorId: 'y', at: 9 }],
      })),
    ]);

    const seqs = [r1.message.seq, r2.message.seq, commitResult.message.seq];
    for (const s of seqs) expect(s).toBeDefined();
    expect(new Set(seqs).size).toBe(seqs.length);

    expect(updated?.reactions).toEqual([{ emoji: '🔥', authorId: 'y', at: 9 }]);
    const reloaded = await repo.get(base.id);
    expect(reloaded?.reactions).toEqual([{ emoji: '🔥', authorId: 'y', at: 9 }]);

    expect(await repo.count(concurrent)).toBe(4); // base + fresh1 + fresh2 + final
    expect(await repo.get(pendingMessageId(nonce))).toBeUndefined();
  });

  it('stores the outbox, read cursors and clears everything', async () => {
    const input = { conversationId: a, body: 'x', ranges: [] };
    await repo.putOutbox({ nonce: 'n2', input, createdAt: 2 });
    await repo.putOutbox({ nonce: 'n1', input, createdAt: 1 });
    expect((await repo.listOutbox()).map((e) => e.nonce)).toEqual(['n1', 'n2']);
    await repo.deleteOutbox('n1');
    expect(await repo.listOutbox()).toHaveLength(1);

    await repo.setReadCursor(a, 10);
    await repo.setReadCursor(a, 12);
    expect(await repo.getReadCursors()).toEqual(new Map([[a, 12]]));
    await repo.clear();
    expect(await repo.count(a)).toBe(0);
    expect((await repo.getReadCursors()).size).toBe(0);
    expect(await repo.listOutbox()).toEqual([]);
    expect(await repo.allocateSeq()).toBe(1);
  });

  it('deletes one conversation: its messages and read position, nothing of another', async () => {
    await repo.upsert(
      incoming({ conversationId: b, authorId: 'z', sentAt: 5, body: 'keep' }),
      mergeDuplicate,
    );
    await repo.setReadCursor(a, 7);
    await repo.setReadCursor(b, 3);
    const inB = await repo.count(b);
    expect(inB).toBeGreaterThan(0);
    expect(await repo.count(a)).toBe(30);
    await repo.deleteConversation(a);
    expect(await repo.count(a)).toBe(0);
    expect(await repo.page(a, { limit: 50 })).toEqual([]);
    expect(await repo.latest(a)).toBeUndefined();
    expect(await repo.get(messageId('x', 1000))).toBeUndefined();
    expect(await repo.getReadCursors()).toEqual(new Map([[b, 3]]));
    expect(await repo.count(b)).toBe(inB);
    // Deleting what is not there is not an error.
    await repo.deleteConversation(a);
    // It can be written to again afterwards.
    await repo.upsert(
      incoming({ conversationId: a, authorId: 'x', sentAt: 9000, body: 'again' }),
      mergeDuplicate,
    );
    expect(await repo.count(a)).toBe(1);
  });

  it('deleting a conversation also removes its queued sends, and only its own', async () => {
    const mine = { conversationId: a, body: 'queued in a', ranges: [] };
    const other = { conversationId: b, body: 'queued in b', ranges: [] };
    const file = new File([new Uint8Array([1, 2])], 'x.png', { type: 'image/png' });
    const withFile = {
      conversationId: a,
      body: 'with file',
      ranges: [],
      attachments: [{ fileName: 'x.png', contentType: 'image/png', data: file }],
    };
    const pendingOf = (nonce: string, conversationId: typeof a) =>
      incoming({
        conversationId,
        authorId: 'me',
        sentAt: 5,
        id: pendingMessageId(nonce),
        nonce,
      });
    await repo.stageOutgoing(pendingOf('qa', a), { nonce: 'qa', input: mine, createdAt: 1 });
    await repo.stageOutgoing(pendingOf('qf', a), { nonce: 'qf', input: withFile, createdAt: 2 });
    await repo.stageOutgoing(pendingOf('qb', b), { nonce: 'qb', input: other, createdAt: 3 });

    await repo.deleteConversation(a);

    expect((await repo.listOutbox()).map((e) => e.nonce)).toEqual(['qb']);
    expect(await repo.get(pendingMessageId('qa'))).toBeUndefined();
    expect(await repo.get(pendingMessageId('qb'))).toBeDefined();
  });

  it('flush resolves once queued writes have landed', async () => {
    const writing = repo.upsert(
      incoming({ conversationId: a, authorId: 'x', sentAt: 123456, body: 'last words' }),
      mergeDuplicate,
    );
    await repo.flush();
    expect((await repo.get(messageId('x', 123456)))?.body).toBe('last words');
    await writing;
  });

  it('(regression) round-trips outbox attachment bytes across persistence', async () => {
    const bytes = new Uint8Array([1, 2, 3, 4, 5]);
    const file = new File([bytes], 'photo.png', { type: 'image/png' });
    const input = {
      conversationId: a,
      body: 'see attached',
      ranges: [],
      attachments: [{ fileName: 'photo.png', contentType: 'image/png', data: file }],
    };
    await repo.putOutbox({ nonce: 'att-1', input, createdAt: 1 });

    const [entry] = await repo.listOutbox();
    expect(entry?.attachmentsLost).toBeFalsy();
    const restored = entry?.input.attachments?.[0];
    expect(restored).toMatchObject({ fileName: 'photo.png', contentType: 'image/png' });
    expect(new Uint8Array(await restored!.data.arrayBuffer())).toEqual(bytes);

    // Committing (or discarding) drops the attachment bytes along with the entry.
    await repo.deleteOutbox('att-1');
    expect(await repo.listOutbox()).toEqual([]);
  });
});

describe('a row stored before bodies were capped', () => {
  it('is cut when it is read back from the database', async () => {
    const repo = await IdbMessageRepository.open(`snowdrop-test-${++dbCounter}`);
    const stored = incoming({
      conversationId: a,
      sentAt: 1,
      body: 'needle ' + 'x'.repeat(70_000),
    });
    await repo.upsertMany([stored], { backfill: false, merge: mergeDuplicate });
    expect((await repo.get(stored.id))?.body).toHaveLength(64 * 1024);
    expect((await repo.latest(a))?.body).toHaveLength(64 * 1024);
    expect((await repo.page(a, { limit: 5 }))[0]?.body).toHaveLength(64 * 1024);
    repo.close();
  });
});
