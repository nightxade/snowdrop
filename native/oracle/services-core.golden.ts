/** What the current services say and store, for `crates/core` to replay. Made-up data only. */
import { test } from 'vitest';
import {
  directConversationId,
  groupConversationId,
  messageId,
  type Contact,
  type Conversation,
  type ConversationId,
  type MessageId,
} from '@/core/domain';
import { createMemoryStorage, type KeyValueStorage } from '@/core/persistence';
import { createStores } from '@/core/stores';
import { AccountSnapshot } from '@/core/services/accountSnapshot';
import { contactChangeLines } from '@/core/services/contactChangeLines';
import { DELETED_MESSAGES_KEY_PREFIX, DeletedMessages } from '@/core/services/deletedMessages';
import { SENT_MARKERS_KEY_PREFIX, SentMarkers } from '@/core/services/sentMarkers';
import { golden, Random } from './golden';

const many = <T>(n: number, make: () => T): T[] => Array.from({ length: n }, make);
const maybe = <T extends object>(random: Random, value: T): T | Record<string, never> =>
  random.chance(0.5) ? value : {};

const NAMES = [
  ...['', 'Ana', 'Ana B', ' Ana  B ', 'Ana\tB', 'Zo\u00eb', 'Zoe\u0308', 'Bo\u202eb', '\u2066Cy'],
  ...['a\u00a0b', 'a\u0085b', '\ufeffDee', 'a\nb', '👍 Eve', 'é\u3000x', '+15550100'],
];

test('contact change lines', () => {
  const random = new Random(81);
  const person = (): Contact => ({
    id: random.pick(['ana', 'bo', 'me']),
    name: random.pick(NAMES),
    color: '#000000',
    ...maybe(random, { profileName: random.pick(NAMES) }),
    ...maybe(random, { number: random.pick(['+15550100', '+15550111']) }),
    ...maybe(random, { avatarVersion: random.int(0, 3) }),
    ...(random.chance(0.05) ? { isSelf: true } : {}),
  });
  const chat = (id: ConversationId, kind: 'direct' | 'group'): Conversation => ({
    id,
    kind,
    title: 'x',
    memberIds: ['me', 'ana', 'bo'].filter(() => random.chance(0.6)),
    adminIds: [],
    expireTimerSec: 0,
    lastActivityAt: 0,
    ...(kind === 'group' && random.chance(0.15) ? { left: true } : {}),
  });
  const cases = many(600, () => {
    const conversations = [
      chat(groupConversationId('g1'), 'group'),
      chat(directConversationId('ana'), 'direct'),
      chat(groupConversationId('g2'), 'group'),
      chat(directConversationId('bo'), 'direct'),
    ].filter(() => random.chance(0.7));
    const next = person();
    const previous = random.chance(0.9) ? { ...person(), id: next.id } : null;
    return {
      previous,
      next,
      conversations,
      selfId: random.pick([null, 'me', 'bo']),
      now: random.int(1, 10_000),
    };
  });
  golden('core', 'contact_change_lines', cases, (it) =>
    contactChangeLines(
      it.previous ?? undefined,
      it.next,
      Object.fromEntries(it.conversations.map((c) => [c.id, c])),
      it.selfId ?? undefined,
      it.now,
    ),
  );
});

type MarkerOp = { nonce: string; sentAt?: number; expiresAt?: number; clear?: true };

test('sent markers', () => {
  const random = new Random(82);
  const key = `${SENT_MARKERS_KEY_PREFIX}:demo`;
  const STARTS = [
    null,
    '{"v":1,"data":{"n2":{"expiresAt":9,"sentAt":3,"x":1},"bad":{"sentAt":"1"},"n1":5}}',
    '{"v":1,"data":[]}',
    '{"v":2,"data":{}}',
    'nonsense',
  ];
  const nonce = () => random.pick(['n1', 'n2', 'n3', 'constructor']);
  const op = (): MarkerOp =>
    random.chance(0.35)
      ? { nonce: nonce(), clear: true }
      : {
          nonce: nonce(),
          sentAt: random.int(1, 99),
          ...maybe(random, { expiresAt: random.int(1, 99) }),
        };
  const cases = many(120, () => ({ start: random.pick(STARTS), ops: random.list(1, 8, op) }));
  golden('core', 'sent_markers', cases, (it) => {
    const storage = createMemoryStorage(it.start === null ? {} : { [key]: it.start });
    const markers = new SentMarkers(storage, () => 'demo');
    return it.ops.map(({ nonce: id, clear, sentAt, expiresAt }) => {
      if (clear) markers.clear(id);
      else
        markers.set(id, {
          sentAt: sentAt as number,
          ...(expiresAt === undefined ? {} : { expiresAt }),
        });
      return {
        stored: storage.getItem(key),
        read: markers.get(id) ?? null,
      };
    });
  });
});

type DeletedOp =
  | { add: 'deleted' | 'expired' | 'chat'; ids: MessageId[] }
  | { clear: ConversationId; sentAt: number; at?: number }
  | { restart: number };

test('deleted messages', () => {
  const random = new Random(83);
  const key = `${DELETED_MESSAGES_KEY_PREFIX}:demo`;
  const chats = [directConversationId('ana'), groupConversationId('g1')];
  const DAY = 24 * 60 * 60 * 1000;
  const STARTS = [
    null,
    `{"v":1,"data":{"ids":["ana:1",""],"cleared":{"dm:ana":50,"group:g1":${5 * DAY}}}}`,
    '{"v":2,"data":{"cleared":{"dm:ana":900},"clearedAt":{"dm:ana":700},"expired":["ana:2"]}}',
    '{"v":3,"data":{}}',
    '{"v":2,"data":null}',
    'nonsense',
  ];
  const id = () => messageId(random.pick(['ana', 'bo']), random.int(1, 6));
  const op = (): DeletedOp => {
    const which = random.int(0, 4);
    if (which === 3)
      return {
        clear: random.pick(chats),
        sentAt: random.pick([-1, 0, 100, 2_000, 9_000, 2 * DAY]),
        ...maybe(random, { at: random.pick([0, 500, 5_000]) }),
      };
    if (which === 4) return { restart: random.pick([10, 1_000, 3 * DAY]) };
    return { add: (['deleted', 'expired', 'chat'] as const)[which]!, ids: random.list(0, 4, id) };
  };
  const cases = many(200, () => ({ start: random.pick(STARTS), ops: random.list(1, 9, op) }));
  golden('core', 'deleted_messages', cases, (it) => {
    const storage: KeyValueStorage = createMemoryStorage(
      it.start === null ? {} : { [key]: it.start },
    );
    let now = 1_000;
    const open = () =>
      new DeletedMessages(
        storage,
        () => 'demo',
        () => now,
      );
    let deleted = open();
    return it.ops.map((o) => {
      if ('restart' in o) {
        now = o.restart;
        deleted = open();
      } else if ('clear' in o) deleted.clearUpTo(o.clear, o.sentAt, o.at);
      else if (o.add === 'deleted') deleted.addMessages(o.ids);
      else if (o.add === 'expired') deleted.addExpired(o.ids);
      else deleted.addChatMessages(o.ids);
      const marks = chats.map((c) => deleted.clearedUpTo(c) ?? null);
      return { marks, stored: storage.getItem(key) };
    });
  });
});

test('account snapshot', () => {
  const random = new Random(84);
  const contact = (id: string): Contact => ({
    id,
    name: random.pick(NAMES),
    color: '#123456',
    ...maybe(random, { number: '+15550100' }),
    ...maybe(random, { avatarUrl: 'data:image/png;base64,AAAA' }),
    ...maybe(random, { blocked: true }),
    ...maybe(random, { avatarVersion: 4 }),
  });
  const chat = (id: string): Conversation => ({
    id: groupConversationId(id),
    kind: 'group',
    title: random.pick(NAMES),
    memberIds: ['me', 'ana'],
    adminIds: ['me'],
    expireTimerSec: random.int(0, 60),
    lastActivityAt: random.int(0, 9_000),
    ...maybe(random, { avatarUrl: 'data:image/png;base64,AAAA' }),
    ...maybe(random, { left: true }),
  });
  const cases = many(40, () => ({
    self: { ...contact('me'), isSelf: true },
    contacts: ['ana', 'bo', 'me'].filter(() => random.chance(0.6)).map(contact),
    conversations: ['g1', 'g2'].filter(() => random.chance(0.6)).map(chat),
  }));
  golden('core', 'account_snapshot', cases, (it): unknown => {
    const stores = createStores();
    stores.session.getState().setSelf(it.self);
    stores.session.getState().markSynced();
    stores.contacts.getState().upsertMany(it.contacts);
    stores.conversations.getState().upsertMany(it.conversations);
    const storage = createMemoryStorage();
    new AccountSnapshot(stores, storage, () => 'demo').save();
    return JSON.parse(storage.getItem('snowdrop.accountSnapshot:demo') ?? 'null') as unknown;
  });
});
