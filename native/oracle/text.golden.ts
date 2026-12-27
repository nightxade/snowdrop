import { test } from 'vitest';
import {
  bodyToPlainText,
  escapeMarkdown,
  parseMarkdownToRanges,
  parseMessageId,
  parseConversationId,
  rangesToSegments,
  TEXT_STYLES,
  type BodyRange,
  type MessageId,
} from '@/core/domain';
import { toMarkdown } from '@/ui/features/chat/lib/toMarkdown';
import { golden, Random } from './golden';

const PIECES = [
  ...['*', '**', '***', '_', '__', '~~', '~', '||', '|', '`', '``', '```', '\\', ' ', '\n', '  '],
  ...['a', 'word', 'snake_case', 'é', '日本', '👍', '👨‍👩‍👧', '𝒳', '(', ')', '.', '“', '+', '￼'],
  ...[
    '\u0085',
    '\ufeff',
    '\u00a0',
    'https://example.org/a_b*c*',
    'HTTP://x.example/~~y~~).',
    'xhttp://a',
    '```rust\nfn\n```',
    'C++\n',
  ],
];

const WRITTEN = [
  '',
  '**bold** *it* _it_ ***both*** ~~no~~ ||hidden|| `code`',
  '__init__.py and snake__case',
  '``a ` b`` and ` x ` and `  `',
  '```ts\nconst a = 1;\n```',
  '```not a tag\nx\n```',
  '*foo**bar* **foo*bar** ab||cd||ef',
  '**a *b** c*',
  '\\*not\\* \\q',
  'https://web.archive.org/web/*/x* and *y*',
  'https://a.example/x\\_y_z_',
  `${'*a '.repeat(200)}${'b* '.repeat(200)}`,
  '**x** '.repeat(600),
];

test('text', () => {
  const random = new Random(1);
  const texts = [
    ...WRITTEN,
    ...Array.from({ length: 1500 }, () => random.list(1, 14, () => random.pick(PIECES)).join('')),
  ];
  golden('domain', 'markdown', texts, parseMarkdownToRanges);
  golden('domain', 'escape_markdown', texts.slice(0, 200), escapeMarkdown);

  const BODIES = ['', 'plain', 'hi ￼ and ￼!', 'a👍b👨‍👩‍👧c', '￼', 'some longer text ￼ here 𝒳𝒴'];
  const range = (): BodyRange => {
    const at = { start: random.int(-2, 30), length: random.int(-1, 12) };
    return random.chance(0.3)
      ? { ...at, mentionId: `p${random.int(1, 3)}` }
      : { ...at, style: random.pick(TEXT_STYLES) };
  };
  const ranged = Array.from({ length: 1500 }, () => ({
    body: random.pick(BODIES),
    ranges: random.list(0, 7, range),
  }));
  golden('domain', 'segments', ranged, ({ body, ranges }) => rangesToSegments(body, ranges));
  golden('domain', 'plain_text', ranged, ({ body, ranges }) => ({
    shown: bodyToPlainText(body, ranges, (id) => `name of ${id}`),
    masked: bodyToPlainText(body, ranges, (id) => `name of ${id}`, { hideSpoilers: true }),
  }));

  const written = Array.from({ length: 1500 }, () => {
    const body = random.list(1, 7, () => random.pick([...PIECES, ' ', 'word', '￼ '])).join('');
    const near = (): BodyRange => {
      const at = { start: random.int(0, body.length), length: random.int(1, 9) };
      return random.chance(0.15)
        ? { ...at, length: 1, mentionId: `p${random.int(1, 3)}` }
        : { ...at, style: random.pick(TEXT_STYLES) };
    };
    return { body, ranges: random.list(0, 5, near) };
  });
  golden('domain', 'to_markdown', [...ranged.slice(0, 300), ...written], ({ body, ranges }) =>
    toMarkdown(body, ranges, (id) => `name of ${id}`),
  );
});

test('ids', () => {
  // Not 'a:' : JavaScript reads an empty number as 0; no id is written that way, and Rust says no.
  const ids = [
    ...['', ':', 'a', ':5', 'a:5', 'a:b:5', 'a:5:sys:group', 'a:5:sys:', 'a:x', 'a:-5', 'a:1.5'],
    ...['pending:abc', '+15550100:1700000000000', 'a:9007199254740993', 'a:5:sys:x:sys:y'],
  ];
  golden('domain', 'message_id', ids, (id) => parseMessageId(id as MessageId));
  const chats = ['', 'dm:', 'dm:a', 'group:', 'group:abc=', 'group', 'DM:a', 'dm:group:x'];
  golden('domain', 'conversation_id', chats, parseConversationId);
});
