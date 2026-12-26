import { test, vi } from 'vitest';
import type { ConversationId } from '@/core/domain';
import { createMemoryStorage, loadVersioned, writeVersioned } from '@/core/persistence/keyValue';
import {
  emojiImageKey,
  expandTextEmoticons,
  extractCustomEmojiNames,
  parseCustomEmojiLibrary,
  parseEmoticonText,
} from '@/core/stores/customEmoji';
import {
  createLocalStore,
  localSchema,
  localSelectors,
  mergeLocalData,
  selectLocalData,
  type LocalData,
  type LocalStore,
} from '@/core/stores/local';
import { golden, Random } from './golden';

/** The record as written, with the fields of each chat in the order a load gives them. */
function written(data: LocalData): string {
  const order = ['pinned', 'muted', 'archived', 'markedUnread', 'draft', 'draftMentions'] as const;
  const conversations = Object.fromEntries(
    Object.entries(data.conversations).map(([id, entry]) => [
      id,
      Object.fromEntries(order.filter((k) => entry[k] !== undefined).map((k) => [k, entry[k]])),
    ]),
  ) as LocalData['conversations'];
  const storage = createMemoryStorage();
  writeVersioned(storage, localSchema, { ...data, conversations });
  return storage.getItem(localSchema.key) as string;
}

const CHATS = ['group:a', 'group:b', 'dm:c'];
const PNG = 'data:image/png;base64,aGVsbG8=';
const EMOJI = ['👍', '❤️', '😂', '🎯', '🎉', ...'abcdefghijklmnopqrstuvwxyz'];
const TEXT = ['', ' ', 'hi', 'hi @Ada', ' x '];

function things(random: Random) {
  const chat = () => random.pick(CHATS);
  const at = () => random.int(1, 9);
  const mentions = () =>
    random.list(0, 2, () => ({ id: random.pick(['u1', 'u2']), label: random.pick(['@A', '@B']) }));
  const emoji = (): unknown => {
    const name = random.pick(['wave', 'shrug', 'a_1+-', 'Bad', '', 'x'.repeat(33)]);
    return random.pick<unknown>([
      { kind: 'image', name, dataUrl: PNG },
      { name, dataUrl: 'data:image/gif;base64,aGk=' },
      { kind: 'image', name, dataUrl: 'data:image/svg+xml;base64,aGk=' },
      { kind: 'image', name, dataUrl: 'data:image/png;base64,broken=' },
      { kind: 'image', name, dataUrl: 'data:image/png;base64,' },
      { kind: 'text', name, text: random.pick(['  ¯\\_(ツ)_/¯ ', 'a\nb', ' ', '🇫🇷'.repeat(200)]) },
      { kind: 'movie', name, dataUrl: PNG },
    ]);
  };
  const sticker = () => ({
    packId: random.pick(['aa01', 'bb02', 'NOT', '']),
    stickerId: random.pick([0, 1, 2, random.int(0, 30), -1, 1.5]),
    ...(random.chance(0.5) ? { emoji: random.pick(['😀', '', 'x'.repeat(33)]) } : {}),
  });
  return { chat, at, mentions, emoji, sticker };
}

type Op = { op: string; [key: string]: unknown };

function ops(random: Random): () => Op {
  const { chat, at, mentions, emoji, sticker } = things(random);
  const makers: (() => Op)[] = [
    () => ({ op: 'saveEmoji', value: emoji() }),
    () => ({ op: 'removeEmoji', name: random.pick(['wave', 'shrug', 'a_1+-']) }),
    () => ({ op: 'pinned', chat: chat(), on: random.chance(0.5) }),
    () => ({
      op: 'muted',
      chat: chat(),
      mute: random.pick<unknown>([true, false, { until: at() }]),
    }),
    () => ({ op: 'archived', chat: chat(), on: random.chance(0.5) }),
    () => ({ op: 'unarchive', chat: chat() }),
    () => ({ op: 'undoArchive', chat: chat(), on: random.chance(0.5) }),
    () => ({ op: 'markedUnread', chat: chat(), on: random.chance(0.5) }),
    () => ({ op: 'draft', chat: chat(), text: random.pick(TEXT) }),
    () => ({ op: 'mentions', chat: chat(), mentions: mentions() }),
    () => ({ op: 'note', contact: random.pick(['u1', 'u2', 'u3']), text: random.pick(TEXT) }),
    () => ({ op: 'reaction', emoji: random.pick(EMOJI) }),
    () => ({ op: 'reaction', emoji: random.pick(EMOJI) }),
    () => ({ op: 'sticker', sticker: sticker() }),
    () => ({ op: 'backfill', key: random.pick(['a\u00001', 'a\u00002', 'b\u00001']), now: at() }),
    () => ({ op: 'played', key: random.pick(['a\u00001', 'a\u00002', 'b\u00001']), now: at() }),
    () => ({ op: 'activity', chat: chat(), at: at() }),
    () => ({ op: 'dropActivity', at: at() }),
    () => ({ op: 'accept', chat: chat(), at: at() }),
    () => ({ op: 'delete', chat: chat(), at: at() }),
    () => ({ op: 'clearDeleted', chat: chat() }),
    () => ({ op: 'grandfather', chats: random.list(0, 2, chat), at: at() }),
    () => ({ op: 'seed', pinned: random.list(0, 2, chat), muted: random.list(0, 2, chat) }),
  ];
  return () => random.pick(makers)();
}

function apply(store: LocalStore, o: Op): string | null {
  const s = store.getState();
  const v = o as unknown as Record<string, never>;
  const chat = v.chat as ConversationId;
  switch (o.op) {
    case 'saveEmoji':
      try {
        s.saveCustomEmoji(v.value);
      } catch (error) {
        return (error as Error).message;
      }
      break;
    case 'removeEmoji':
      s.removeCustomEmoji(v.name);
      break;
    case 'pinned':
      s.setPinned(chat, v.on);
      break;
    case 'muted':
      s.setMuted(chat, v.mute);
      break;
    case 'archived':
      s.setArchived(chat, v.on);
      break;
    case 'unarchive':
      s.unarchive(chat);
      break;
    case 'undoArchive':
      s.patchConversation(chat, { archived: false, pinned: v.on });
      break;
    case 'markedUnread':
      s.setMarkedUnread(chat, v.on);
      break;
    case 'draft':
      s.setDraft(chat, v.text);
      break;
    case 'mentions':
      s.setDraftMentions(chat, v.mentions);
      break;
    case 'note':
      s.setNote(v.contact, v.text);
      break;
    case 'reaction':
      s.noteReactionUsed(v.emoji);
      break;
    case 'sticker':
      s.noteStickerSent(v.sticker);
      break;
    case 'backfill':
      vi.setSystemTime(v.now);
      s.markBackfillRequested(v.key);
      break;
    case 'played':
      vi.setSystemTime(v.now);
      s.markVoiceNotePlayed(v.key);
      break;
    case 'activity':
      s.noteUnreadActivity(chat, v.at);
      break;
    case 'dropActivity':
      s.dropUnreadActivity(v.at);
      break;
    case 'accept':
      s.markAccepted(chat, v.at);
      break;
    case 'delete':
      s.markDeleted(chat, v.at);
      break;
    case 'clearDeleted':
      s.clearDeleted(chat);
      break;
    case 'grandfather':
      s.grandfather(v.chats, v.at);
      break;
    case 'seed':
      s.seedDefaults({ pinned: v.pinned, muted: v.muted });
      break;
  }
  return null;
}

test('local operations', () => {
  vi.useFakeTimers();
  const random = new Random(21);
  const make = ops(random);
  const runs = Array.from({ length: 150 }, () => random.list(3, 40, make));
  golden('core', 'stores_local', runs, (run) => {
    const store = createLocalStore();
    return run.map((o) => ({
      error: apply(store, o),
      written: written(selectLocalData(store.getState())),
      quick: localSelectors.quickReactions(store.getState()),
    }));
  });

  const data = (): LocalData => {
    const store = createLocalStore();
    for (const o of random.list(0, 25, make)) apply(store, o);
    return selectLocalData(store.getState());
  };
  const pairs = Array.from({ length: 150 }, () => [written(data()), written(data())]);
  golden('core', 'stores_local_merge', pairs, (pair) => {
    const [a, b] = pair.map((raw) =>
      loadVersioned(createMemoryStorage({ [localSchema.key]: raw }), localSchema),
    ) as [LocalData, LocalData];
    return written(mergeLocalData(a, b));
  });
  vi.useRealTimers();
});

test('local records', () => {
  vi.spyOn(console, 'warn').mockImplementation(() => undefined);
  const random = new Random(22);
  const { emoji, sticker } = things(random);
  const junk = (): unknown =>
    random.pick<unknown>([null, true, false, 0, -1, 7, 4, 'x', '', ' ', [], {}, { until: 3 }]);
  const key = () =>
    random.pick(['group:a', 'dm:c', 'dm:', 'nope', 'constructor', '__proto__', 'x'.repeat(33)]);
  const record = (value: () => unknown): unknown =>
    random.chance(0.1)
      ? junk()
      : Object.fromEntries(random.list(0, 4, () => [key(), value()] as const));
  const entry = () =>
    random.chance(0.1)
      ? junk()
      : {
          pinned: junk(),
          muted: random.pick<unknown>([true, false, { until: 7 }, { until: 'x' }, 'yes']),
          archived: junk(),
          markedUnread: junk(),
          draft: random.pick<unknown>([...TEXT, 3]),
          draftMentions: random.pick<unknown>([
            [{ id: 'u', label: 'U' }, { id: 1 }, 'x', { id: 'v', label: 'V', extra: 1 }],
            [],
            {},
          ]),
          unknown: 1,
        };
  const list = (value: () => unknown) => (random.chance(0.1) ? junk() : random.list(0, 5, value));
  const fields: Record<string, () => unknown> = {
    recentStickers: () => list(sticker),
    customEmoji: () => list(emoji),
    conversations: () => record(entry),
    contactNotes: () => record(junk),
    reactionUsage: () => record(junk),
    backfillRequested: () => record(junk),
    playedVoiceNotes: () => record(junk),
    acceptedChats: () => record(junk),
    deletedChats: () => record(junk),
    unreadActivity: () =>
      record(() => list(() => random.pick<unknown>([1, 1, 5, 0, -2, 1.5, 'x']))),
    requestsSeeded: junk,
    seeded: junk,
    other: junk,
  };
  const inputs = Array.from({ length: 500 }, () => {
    if (random.chance(0.03)) return JSON.stringify({ v: 1, data: junk() });
    const data = Object.entries(fields)
      .filter(() => random.chance(0.5))
      .map(([name, value]) => [name, value()] as const);
    return JSON.stringify({ v: random.pick([0, 1, 1, 1, 2]), data: Object.fromEntries(data) });
  });
  golden('core', 'stores_local_load', inputs, (raw) =>
    written(loadVersioned(createMemoryStorage({ [localSchema.key]: raw }), localSchema)),
  );
});

test('custom emoji', async () => {
  const random = new Random(23);
  const { emoji } = things(random);
  const piece = () =>
    random.pick([':', 'wave', 'shrug', ' ', 'A', '_', ':wave:', ':shrug:', 'é', 'x'.repeat(33)]);
  const text = () => random.list(0, 8, piece).join('');
  golden('core', 'stores_emoji_text', Array.from({ length: 300 }, text), (value) => ({
    names: extractCustomEmojiNames(value),
    expanded: expandTextEmoticons(value, parseCustomEmojiLibrary(LIBRARY)),
    escaped: expandTextEmoticons(value, parseCustomEmojiLibrary(LIBRARY), (t) => `<${t}>`),
    emoticon: parseEmoticonText(value),
  }));
  golden(
    'core',
    'stores_emoji_library',
    Array.from({ length: 200 }, () => random.list(0, 6, emoji)),
    (items) => parseCustomEmojiLibrary(items),
  );
  const urls = [PNG, '', 'data:image/gif;base64,aGk=', 'é🎉'];
  const keys = await Promise.all(urls.map((url) => emojiImageKey(url)));
  golden('core', 'stores_emoji_key', urls, (url) => keys[urls.indexOf(url)]);
});

const LIBRARY = [
  { kind: 'text', name: 'shrug', text: '¯\\_(ツ)_/¯' },
  { kind: 'image', name: 'wave', dataUrl: PNG },
];
