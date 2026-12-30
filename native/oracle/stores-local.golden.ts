import { test, vi } from 'vitest';
import type { ConversationId, LocalConversationState, MuteState } from '@/core/domain';
import { createMemoryStorage, loadVersioned, writeVersioned } from '@/core/persistence/keyValue';
import {
  emojiImageKey,
  expandTextEmoticons,
  extractCustomEmojiNames,
  parseCustomEmojiLibrary,
  parseEmoticonText,
  type CustomEmoji,
} from '@/core/stores/customEmoji';
import {
  createLocalStore,
  localSchema,
  localSelectors,
  mergeLocalData,
  selectLocalData,
  type LocalData,
  type LocalStore,
  type RecentSticker,
} from '@/core/stores/local';
import { golden, Random } from './golden';

/** The record as written, with the fields of each chat in the order a load gives them. */
function written(data: LocalData): string {
  const order = ['pinned', 'muted', 'archived', 'markedUnread', 'draft', 'draftMentions'] as const;
  const ordered = (entry: LocalConversationState) =>
    Object.fromEntries(order.filter((k) => entry[k] !== undefined).map((k) => [k, entry[k]]));
  const conversations = Object.fromEntries(
    Object.entries(data.conversations).map(([id, entry]) => [
      id,
      ordered(entry) as unknown as LocalConversationState,
    ]),
  );
  const storage = createMemoryStorage();
  writeVersioned(storage, localSchema, { ...data, conversations });
  return storage.getItem(localSchema.key) as string;
}

const CHATS = ['group:a', 'group:b', 'dm:c'] as ConversationId[];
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

type Op =
  | { op: 'saveEmoji'; value: unknown }
  | { op: 'removeEmoji'; name: string }
  | {
      op: 'pinned' | 'archived' | 'undoArchive' | 'markedUnread';
      chat: ConversationId;
      on: boolean;
    }
  | { op: 'muted'; chat: ConversationId; mute: MuteState }
  | { op: 'unarchive' | 'clearDeleted'; chat: ConversationId }
  | { op: 'draft'; chat: ConversationId; text: string }
  | { op: 'mentions'; chat: ConversationId; mentions: { id: string; label: string }[] }
  | { op: 'note'; contact: string; text: string }
  | { op: 'reaction'; emoji: string }
  | { op: 'sticker'; sticker: RecentSticker }
  | { op: 'backfill' | 'played'; key: string; now: number }
  | { op: 'activity' | 'accept' | 'delete'; chat: ConversationId; at: number }
  | { op: 'dropActivity'; at: number }
  | { op: 'grandfather'; chats: ConversationId[]; at: number }
  | { op: 'seed'; pinned: ConversationId[]; muted: ConversationId[] };

function ops(random: Random): () => Op {
  const { chat, at, mentions, emoji, sticker } = things(random);
  const makers: (() => Op)[] = [
    () => ({ op: 'saveEmoji', value: emoji() }),
    () => ({ op: 'removeEmoji', name: random.pick(['wave', 'shrug', 'a_1+-']) }),
    () => ({ op: 'pinned', chat: chat(), on: random.chance(0.5) }),
    () => ({
      op: 'muted',
      chat: chat(),
      mute: random.pick<MuteState>([true, false, { until: at() }]),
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
  switch (o.op) {
    case 'saveEmoji':
      try {
        s.saveCustomEmoji(o.value as CustomEmoji);
      } catch (error) {
        return (error as Error).message;
      }
      break;
    case 'removeEmoji':
      s.removeCustomEmoji(o.name);
      break;
    case 'pinned':
      s.setPinned(o.chat, o.on);
      break;
    case 'muted':
      s.setMuted(o.chat, o.mute);
      break;
    case 'archived':
      s.setArchived(o.chat, o.on);
      break;
    case 'unarchive':
      s.unarchive(o.chat);
      break;
    case 'undoArchive':
      s.patchConversation(o.chat, { archived: false, pinned: o.on });
      break;
    case 'markedUnread':
      s.setMarkedUnread(o.chat, o.on);
      break;
    case 'draft':
      s.setDraft(o.chat, o.text);
      break;
    case 'mentions':
      s.setDraftMentions(o.chat, o.mentions);
      break;
    case 'note':
      s.setNote(o.contact, o.text);
      break;
    case 'reaction':
      s.noteReactionUsed(o.emoji);
      break;
    case 'sticker':
      s.noteStickerSent(o.sticker);
      break;
    case 'backfill':
      vi.setSystemTime(o.now);
      s.markBackfillRequested(o.key);
      break;
    case 'played':
      vi.setSystemTime(o.now);
      s.markVoiceNotePlayed(o.key);
      break;
    case 'activity':
      s.noteUnreadActivity(o.chat, o.at);
      break;
    case 'dropActivity':
      s.dropUnreadActivity(o.at);
      break;
    case 'accept':
      s.markAccepted(o.chat, o.at);
      break;
    case 'delete':
      s.markDeleted(o.chat, o.at);
      break;
    case 'clearDeleted':
      s.clearDeleted(o.chat);
      break;
    case 'grandfather':
      s.grandfather(o.chats, o.at);
      break;
    case 'seed':
      s.seedDefaults({ pinned: o.pinned, muted: o.muted });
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
