/** What is shown of a message that was found, and which of it was searched for. */
import { test } from 'vitest';
import { queryTerms, snippetParts } from '@/ui/features/search/model';
import { golden, Random } from './golden';

const WORDS = [
  ...['Lunch', 'at', 'noon,', 'lunch', 'Café', 'cafe\u0301', 'Straße', 'İstanbul', '😀', '👍🏽'],
  ...['\n\n', '\t', '\u00a0', 'needle', 'zneedley', '山田', '한글', 'aaaa', 'ﬁn', 'https://a.co/b'],
];
const TERMS = [
  'lunch',
  'noon',
  'cafe',
  'CAFÉ',
  'needle',
  'aa',
  '😀',
  '山',
  'i',
  'strasse',
  'zz',
  'e',
];

test('snippets', () => {
  const random = new Random(77);
  const cases = Array.from({ length: 700 }, () => {
    const long = random.chance(0.6);
    const words = () =>
      random.list(0, long ? 60 : 6, () =>
        random.chance(0.1) ? '😀'.repeat(random.int(1, 70)) : random.pick(WORDS),
      );
    return {
      text: words().join(random.chance(0.9) ? ' ' : ''),
      query: random.list(1, 3, () => random.pick(TERMS)).join(' '),
    };
  });
  golden('view', 'snippets', cases, ({ text, query }) =>
    snippetParts(text, queryTerms(query)).map((part) => [part.text, part.hit]),
  );
});
