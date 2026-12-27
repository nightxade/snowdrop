/** Writing a message: mentions while the text changes, what is typed at the caret, and marks. */
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { test } from 'vitest';
import shortcodes from 'emojibase-data/en/shortcodes/github.json';
import { searchEmoji, type EmojiEntry } from '@/ui/features/chat/composer/emojiIndex';
import { wrapSelection } from '@/ui/features/chat/composer/formatting';
import {
  encodeMentions,
  pickMention,
  reconcileMentions,
  type MentionState,
} from '@/ui/features/chat/composer/mentionTokens';
import { findTrigger } from '@/ui/features/chat/composer/triggers';
import { withoutExtraSelector } from '@/ui/features/chat/composer/useAutocomplete';
import { golden, write } from './golden';

/** `text` in place of the `remove` units at `at`; by undo or paste, or as a pick of someone. */
interface Edit {
  at: number;
  remove?: number;
  text: string;
  back?: boolean;
  pick?: string;
}

const pick = (at: number, remove: number, label: string, id: string): Edit => ({
  at,
  remove,
  text: `${label} `,
  pick: id,
});

const SAM = '@Sam';
const STORIES: Edit[][] = [
  [{ at: 0, text: 'hi @S' }, pick(3, 2, SAM, 'a'), { at: 8, text: 'there' }],
  // Typed, not picked.
  [{ at: 0, text: 'hi @Sam there' }],
  // The end of it is deleted, and typed again by hand.
  [pick(0, 0, SAM, 'a'), { at: 3, remove: 1, text: '' }, { at: 3, text: 'm' }],
  // The same, but undone.
  [pick(0, 0, SAM, 'a'), { at: 3, remove: 1, text: '' }, { at: 3, text: 'm', back: true }],
  // Cut, and pasted elsewhere.
  [
    { at: 0, text: 'ask ' },
    pick(4, 0, SAM, 'a'),
    { at: 4, remove: 5, text: '' },
    { at: 0, text: '@Sam ', back: true },
  ],
  // Two people of one name: the first is deleted, the second stays who they are.
  [pick(0, 0, SAM, 'a'), pick(5, 0, SAM, 'b'), { at: 0, remove: 5, text: '' }],
  [pick(0, 0, SAM, 'b'), pick(0, 0, SAM, 'a'), { at: 5, remove: 5, text: '' }],
  // A typed one between two that were picked.
  [pick(0, 0, SAM, 'a'), pick(5, 0, SAM, 'b'), { at: 5, text: '@Sam ' }],
  // Letters right after it, or right before.
  [pick(0, 0, SAM, 'a'), { at: 4, remove: 1, text: 'my' }],
  [pick(0, 0, SAM, 'a'), { at: 4, remove: 1, text: ', hello' }],
  [pick(0, 0, SAM, 'a'), { at: 0, text: 'x' }],
  [pick(0, 0, SAM, 'a'), { at: 4, text: '\u{1D4D0}' }],
  // Names that begin alike.
  [pick(0, 0, '@Sam Lee', 'l'), pick(9, 0, SAM, 'a')],
  [pick(0, 0, '@Sam Lee', 'l'), { at: 4, remove: 4, text: '' }],
  // Past an emoji, which is two units, and with characters a pattern would mind.
  [{ at: 0, text: '😀😀 ' }, pick(5, 0, '@Jo (R.D.) 🐢', 'j'), { at: 0, remove: 2, text: '' }],
  // All of it goes, and comes back.
  [
    pick(0, 0, SAM, 'a'),
    pick(5, 0, '@Bo', 'b'),
    { at: 0, remove: 9, text: 'x' },
    { at: 0, remove: 1, text: '@Sam @Bo ', back: true },
  ],
  // Picked again over what was picked.
  [pick(0, 0, SAM, 'a'), pick(0, 5, SAM, 'b')],
  // Someone taken out, then someone else of that name.
  [pick(0, 0, SAM, 'a'), { at: 0, remove: 5, text: '' }, pick(0, 0, SAM, 'b')],
  // A paste of a name nobody took out.
  [pick(0, 0, SAM, 'a'), { at: 5, text: 'and @Sam', back: true }],
];

test('mentions while the text changes', () => {
  golden('view', 'mentions', STORIES, (story) => {
    let text = '';
    let state: MentionState = { tokens: [], stash: [] };
    return story.map(({ at, remove = 0, text: put, back = false, pick: id }) => {
      const next = text.slice(0, at) + put + text.slice(at + remove);
      state = reconcileMentions(text, next, state, { start: at, end: at + remove }, back);
      text = next;
      if (id) state = pickMention(state, { id, label: put.trimEnd() }, text, at);
      const sent = encodeMentions(text, state.tokens);
      return { ...sent, kept: state.tokens };
    });
  });
});

test('what is typed at the caret', () => {
  const texts = [
    '@',
    '@sa',
    'hi @sa',
    'hi@sa',
    '(@sa',
    '"@sa',
    '@sa m',
    '@@sa',
    'a@b',
    '\u00a0@x',
    `@${'n'.repeat(32)}`,
    `@${'n'.repeat(33)}`,
    '@😀é',
    ':',
    ':s',
    ':so',
    ':SO',
    'x :so',
    'x:so',
    '10:30',
    'http://a',
    ':+1',
    ':a b',
    ':a_-+9',
    '😭:so',
    '👋🏽:so',
    '❤️:so',
    '1️⃣:so',
    '🇳🇱:so',
    ':wave::so',
    'a:wave::so',
    ':wave:x:so',
    '::so',
    ':wave: :so',
    `:${'n'.repeat(32)}`,
    `:${'n'.repeat(33)}`,
    ':wave:',
    ' ',
    '',
    'one\n@two',
    'one\n:two',
    '[:ab',
    "'@ab",
    '@ab:cd',
    ':ab@cd',
    '…@ab',
    ...[
      '/',
      '/s',
      '/Shr',
      '/me ',
      ' /me',
      '/1a',
      '/a1',
      '/a-b_c',
      '/a+',
      '/-a',
      '/é',
      '/me:so',
      '/a/b',
      'x/a',
    ],
  ];
  golden('view', 'triggers', texts, (text) => findTrigger(text, text.length));
});

test('marks around what is selected', () => {
  const cases = ['b', 'i', 'X', 'x', 'B', 'c'].flatMap((key) =>
    [
      ['some words', 5, 10],
      ['some words', 5, 5],
      ['', 0, 0],
      ['**bold**', 2, 6],
      ['*it*', 1, 3],
      ['~~gone~~ 😀', 2, 6],
      ['😀 x', 0, 2],
    ].flatMap(([value, start, end]) =>
      [false, true].map((shift) => ({ key, shift, value, start, end })),
    ),
  ) as { key: string; shift: boolean; value: string; start: number; end: number }[];
  golden('view', 'marks', cases, ({ key, shift, value, start, end }) => {
    let answer: unknown = null;
    const event = {
      key,
      ctrlKey: true,
      metaKey: false,
      altKey: false,
      shiftKey: shift,
      currentTarget: { value, selectionStart: start, selectionEnd: end },
    } as unknown as Parameters<typeof wrapSelection>[0];
    wrapSelection(event, (from, to, text, left, right) => {
      answer = { text: value.slice(0, from) + text + value.slice(to), selected: [left, right] };
    });
    return answer;
  });
});

test('emoji by their names', () => {
  interface Raw {
    emoji: string;
    hexcode: string;
    label: string;
    version: number;
    group?: number;
  }
  const file = resolve('node_modules/emojibase-data/en/data.json');
  const raw = JSON.parse(readFileSync(file, 'utf8')) as Raw[];
  // As `emojiIndex.ts` builds its index.
  const index: EmojiEntry[] = raw.flatMap((e) => {
    const codes = (shortcodes as Record<string, string | string[]>)[e.hexcode];
    if (e.group === undefined || e.version > 15 || codes === undefined) return [];
    return [{ emoji: e.emoji, shortcodes: [codes].flat(), label: e.label }];
  });
  const lines = index.map((e) => [withoutExtraSelector(e.emoji), ...e.shortcodes].join('\t'));
  write(resolve('native/crates/view/src/compose/names.tsv'), `${lines.join('\n')}\n`);
  const asked = ['so', 'SO', 'heart', '+1', 'wa', 'thumbs', 'zzz', 'flag', 'e-', '100', 'joy'];
  golden('view', 'emoji_names', asked, (query) =>
    searchEmoji(index, query, 8).map(({ entry, code }) => [
      withoutExtraSelector(entry.emoji),
      code,
    ]),
  );
});
