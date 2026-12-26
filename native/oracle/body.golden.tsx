// @vitest-environment happy-dom
/**
 * How the text of a message is drawn: which piece is bold, a link, a mention, hidden, in a block
 * of code or a picture. Read from the real `MessageBody`.
 */
import { cleanup, render } from '@testing-library/react';
import { afterEach, test } from 'vitest';
import { MENTION_PLACEHOLDER, TEXT_STYLES, type BodyRange } from '@/core/domain';
import { MessageBody } from '@/ui/features/chat/message/MessageBody';
import { golden, Random } from './golden';

afterEach(cleanup);

interface Input {
  body: string;
  ranges: BodyRange[];
  /** The custom emoji there are pictures of. */
  emoji: string[];
  links: boolean;
}

const MARKS: Partial<Record<string, string>> = {
  STRONG: 'bold',
  EM: 'italic',
  S: 'strike',
  CODE: 'code',
  PRE: 'block',
};

/** `[text, marks, link, spoiler, mention]` for every piece of text, in order. */
function pieces(root: Element): unknown[] {
  const spoilers = [...root.querySelectorAll('[aria-label^="Spoiler"]')];
  const out: unknown[][] = [];
  let before: Element | null = null;
  const walk = (node: Node): void => {
    if (node instanceof Element && node.tagName !== 'IMG') {
      node.childNodes.forEach(walk);
      return;
    }
    const text = node instanceof Element ? node.getAttribute('alt') : node.textContent;
    if (!text) return;
    const marks = new Set<string>(node instanceof Element ? ['picture'] : []);
    let link: string | null = null;
    let spoiler: number | null = null;
    let mention: string | null = null;
    for (let at = node.parentElement; at && at !== root; at = at.parentElement) {
      const mark = MARKS[at.tagName];
      if (mark) marks.add(mark);
      if (at.tagName === 'A') link = at.getAttribute('href');
      if (at.tagName === 'BUTTON') mention = at.hasAttribute('data-self') ? 'me' : 'other';
      const hidden = spoilers.indexOf(at);
      if (hidden >= 0) spoiler = hidden;
    }
    const piece = [text, [...marks].sort(), link, spoiler, mention];
    // React may cut one text into several nodes.
    const last = out.at(-1);
    const plain = link === null && mention === null && !marks.has('picture');
    const goesOn = plain || node.parentElement === before;
    before = marks.has('picture') ? null : node.parentElement;
    if (last && goesOn && JSON.stringify(last.slice(1)) === JSON.stringify(piece.slice(1)))
      last[0] = `${last[0] as string}${text}`;
    else out.push(piece);
  };
  walk(root);
  return out;
}

const PIECES = [
  ...['plain ', 'word', ' ', '\n', '\n\n', 'pay', 'pal.com', 'example.com', 'https://x.org/a(b)'],
  ...['👍', '👨‍👩‍👧', '🇳🇱', '❤', '❤️', '1️⃣', '1', '©', '👋🏽', ':wave:', ':cat:', ':nope:', ':'],
  ...[MENTION_PLACEHOLDER, MENTION_PLACEHOLDER, 'let x = 1;', '日本', '.', ','],
];

const WRITTEN: Input[] = [
  { body: 'pay:cat:pal.com pay:nope:pal.com', ranges: [], emoji: ['cat'], links: true },
  { body: 'https://x.org/:cat:', ranges: [], emoji: ['cat'], links: true },
  ...['👍', '👍👍 👍\n👍', '❤', '❤️', '🇳🇱', '1️⃣', '123', '👍a', ':cat:', ':cat::cat: 👍', ':nope:']
    .concat(['👍'.repeat(10), '👍'.repeat(11), ' ', '👨‍👩‍👧‍👦', '👋🏽', '™️', '☺', '#️⃣', '#⃣', '🏴󠁧󠁢󠁥󠁮󠁧󠁿'])
    .map((body) => ({ body, ranges: [], emoji: ['cat'], links: true })),
  { body: 'a.co '.repeat(1000), ranges: [], emoji: [], links: true },
  { body: 'a.co '.repeat(1001), ranges: [], emoji: [], links: true },
  { body: ':a:'.repeat(1000), ranges: [], emoji: ['a'], links: true },
  { body: ':a:'.repeat(1001), ranges: [], emoji: ['a'], links: true },
];

test('bodies', () => {
  const random = new Random(42);
  const made = Array.from({ length: 2500 }, (): Input => {
    const body = random.list(1, 8, () => random.pick(PIECES)).join('');
    const ranges = random.list(0, 5, (): BodyRange => {
      const at = { start: random.int(0, body.length), length: random.int(1, 14) };
      return { ...at, style: random.pick(TEXT_STYLES) };
    });
    for (let at = body.indexOf(MENTION_PLACEHOLDER); at >= 0;) {
      if (random.chance(0.8))
        ranges.push({ start: at, length: 1, mentionId: random.pick(['me', 'ana']) });
      at = body.indexOf(MENTION_PLACEHOLDER, at + 1);
    }
    const emoji = ['wave', 'cat'].filter(() => random.chance(0.6));
    return { body, ranges, emoji, links: random.chance(0.8) };
  });
  golden('view', 'bodies', [...WRITTEN, ...made], ({ body, ranges, emoji, links }) => {
    const { container, unmount } = render(
      <MessageBody
        body={body}
        ranges={ranges}
        selfId="me"
        nameFor={(id) => (id === 'me' ? 'Juniper' : 'Ana')}
        linksEnabled={links}
        resolveCustomEmoji={(name) => (emoji.includes(name) ? `data:${name}` : undefined)}
      />,
    );
    const root = container.firstElementChild as HTMLElement;
    const drawn = { jumbo: root.hasAttribute('data-jumbo'), pieces: pieces(root) };
    unmount();
    return drawn;
  });
});
