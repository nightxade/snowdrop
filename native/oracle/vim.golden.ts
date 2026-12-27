/** What Vim's keys do, at many places of a few texts. */
import { test } from 'vitest';
import { parseKeySequence } from '@/core/commands';
import {
  createVimState,
  feed,
  modeLabel,
  selectionFor,
  sync,
} from '@/ui/plugins/vim/engine/engine';
import { golden, write } from './golden';
import { resolve } from 'node:path';

const TEXTS = [
  '|',
  '|one two-three  four',
  'one tw|o-three  four',
  'one two-three | four',
  'one two-three  fou|r',
  '|  if (a, [b "c d" e]) {\n    x(1)\n  }\n\nend',
  '  if (a, [b "c| d" e]) {\n    x(1)\n  }\n\nend',
  '  if (a, [|b "c d" e]) {\n    x(1)\n  }\n\nend',
  '  if (a, [b "c d" e]) {\n    x(|1)\n  }\n\nend',
  '  if (a, [b "c d" e]) {\n    x(1)\n  }\n|\nend',
  '  if (a, [b "c d" e]) {\n    x(1)\n  }\n\ne|nd',
  "it's 'q|uo\\'te' ok",
  'hé|llo 👨‍👩‍👧 wörld_1 🇫🇷🇩🇪!日本',
  'héllo |👨‍👩‍👧 wörld_1 🇫🇷🇩🇪! 日本',
  'héllo 👨‍👩‍👧 wörld_1 🇫🇷|🇩🇪! 日本',
  '\tta|b\n \t x\nLong ß line',
];

const MOTIONS = [
  ...['h', 'l', 'j', 'k', 'w', 'W', 'b', 'B', 'e', 'E', '0', '^', '$', 'gg', 'G', '%'],
  ...['fo', 'Fo', 'to', 'To', 'f ', 'T ', 'f(', 't)', '<BS>', '<End>'],
];
const OBJECTS = ['w', 'W', '"', "'", '`', '(', 'b', '[', '{', 'B', '<'].flatMap((o) => [
  `i${o}`,
  `a${o}`,
]);
const counted = (keys: string[]) => keys.flatMap((k) => [k, `2${k}`, `3${k}`]);

const NORMAL = [
  ...counted(MOTIONS),
  ...['fo;', 'fo,', 'to;', 'to;,', '$F ;', '2jk', '$jj', 'jjkk', '12G'],
  ...['d', 'c', 'y', '>', '<'].flatMap((op) =>
    [...counted([...MOTIONS, op]), ...OBJECTS, '2i(', '2a('].map((k) => op + k),
  ),
  ...counted(['x', 'X', 's', 'rZ', '~', 'J', 'D', 'C', 'S', 'Y', '<Del>', 'r<CR>', '<S-CR>']),
  ...['ywP', 'yw3p', 'yyp', 'yyP', 'yy2p', 'yyjp', 'yyGp', 'ddP', '"+dw', '"ayw'],
  ...[
    'iab<Esc>',
    'a👍<Esc>',
    'Ix<Esc>',
    'Ax<Esc>',
    '3iab<Esc>',
    '2Ax<CR>y<Esc>',
    'ox<Esc>',
    'Ox<Esc>',
  ],
  ...[
    'x.',
    '2x3.',
    'dw.',
    'dd.',
    'ciwX<Esc>w.',
    'ccx<Esc>j.',
    'iZ<Esc>w.',
    '3iab<Esc>2.',
    'J.',
    '~.',
  ],
  ...['"adw2.', 'ox<Esc>.', 'cwa<BS>b<Esc>w.', '>>.', 'xp.'],
  ...[
    'xu',
    'dwdwu',
    'dwdw2u<C-r>',
    'iabc<Esc>u',
    'iabc<Esc>u<C-r>',
    'dGu',
    'ddu.',
    'Axyz<Esc>ggu<C-r>',
  ],
  ...['q', 'gt', 'dq', '<Esc>', '<CR>', '2<Esc>', '"', 'd2', '<C-v>'],
];
const VISUAL = ['v', 'V'].flatMap((v) => [
  ...['', 'e', '2w', 'b', '$', 'l', ...OBJECTS].flatMap((m) =>
    ['', 'd', 'y', 'c', 'p', '~'].map((k) => v + m + k),
  ),
  ...[
    'x',
    'X',
    'D',
    's',
    'C',
    'S',
    'R',
    'Y',
    '>',
    '<',
    '2>',
    'u',
    'U',
    'rx',
    'J',
    'P',
    'o',
    'v',
    'V',
  ].map((k) => `${v}e${k}`),
  ...['ywvep', 'yyvep', 'yyVp', 'ywVP', 'vedu', 'veoh', '<CR>', 'g'].map((k) =>
    k.startsWith('y') ? k : v + k,
  ),
]);

function press(marked: string, keys: string): string {
  const cursor = marked.indexOf('|');
  let state = createVimState(marked.replace('|', ''), cursor, 'normal');
  let effects = 0;
  for (const token of parseKeySequence(keys)) {
    const fed = feed(state, token);
    state = fed.state;
    effects += fed.effects.length;
    if (fed.handled || state.mode !== 'insert') continue;
    let at = state.cursor;
    const typed = token === '<CR>' ? '\n' : token === '<BS>' ? '' : token;
    const from = token === '<BS>' ? Math.max(0, at - 1) : at;
    const text = state.text.slice(0, from) + typed + state.text.slice(at);
    at = from + typed.length;
    state = sync(state, { text, selectionStart: at, selectionEnd: at });
  }
  const { start, end } = selectionFor(state);
  const { text, linewise } = state.register;
  const shown = `${state.text.slice(0, state.cursor)}|${state.text.slice(state.cursor)}`;
  return `${shown} ${modeLabel(state.mode)} (${start}, ${end}) ${text}${linewise ? '/' : ''} ${effects}`;
}

test('keys', () => {
  golden('vim', 'keys', [...new Set([...NORMAL, ...VISUAL])], (keys) =>
    TEXTS.map((text) => press(text, keys)),
  );
  write(
    resolve('native/crates/vim/tests/golden/texts.json'),
    `${JSON.stringify(TEXTS, null, 1)}\n`,
  );
});
