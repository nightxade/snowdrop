/** Which parts of a text are web addresses. */
import { test } from 'vitest';
import { explicitUrls, findLinks, type FoundLink } from '@/ui/features/chat/lib/links';
import { golden, Random } from './golden';

const PIECES = [
  ...['a', 'x', '1', '-', '--', '_', '.', '..', '...', ':', '/', '//', '?', '#', '@', '%', '&'],
  ...['(', ')', '[', ']', '{', '}', '"', "'", ',', ';', '!', '!!', ' ', ' ', ' ', '\n', '\u0085'],
  ...[
    '<',
    '>',
    '=',
    '$',
    '+',
    '|',
    '`',
    '^',
    '～',
    '｜',
    '。',
    '”',
    '…',
    '\u202e',
    '\u200b',
    '\ufeff',
  ],
  ...[
    'example',
    'localhost',
    'www',
    'com',
    'COM',
    'co.uk',
    'org',
    'рф',
    'РФ',
    'xn--p1ai',
    'xn--a-',
  ],
  ...['é', '日本', '👍', '𝒳', '𐄀', '\u00ad', ':80', ':65535', ':65536', ':06553', ':123456'],
  ...['example.com', 'a.b.co', 'http:', 'https://', 'HTTP://', 'ftp://', 'mailto:', 'x.org/a'],
  ...['me@', 'user:pw@', 'I’m', 'a.txt', 'b.rs', '.museum', '.name'],
];

const LONG = 'a'.repeat(62);
const WRITTEN = [
  '',
  'visit example.com now, or www.example.com/path?q=1#top.',
  'sub.example.co.uk, ok',
  'a.com then https://b.org/x then c.net',
  'mail me@example.com, 1.2.3.4 and notes.txt',
  'mailto:a@b.com ftp://x.com/f //y.com/(z.com) ftp://u:p@x.com/a.com',
  'https://en.wikipedia.org/wiki/Foo_(bar)) and x.org/Foo_(bar))',
  'https://evil.com/\u202Efdp.exe x\u202Eexample.com',
  'see https://x.org/a” x.org/a” x.org/a’s',
  'x.co/a...b x.co/a... x.co/a--b x.co/a,,b x.co/a;b; x.co/!!a!! x.co/a?? x.co/"a b" x.co/"a"b',
  "x.co/I'm_king x.co/'a' x.co/' x.co/'- x.co/[a b] x.co/[a] x.co/{a}{ x.co/(a(b)",
  'example.com:80 example.com:65536/a example.com:a example.com:8080. example.com:',
  `${LONG}a.com ${LONG}ab.com x.${LONG}ab.com ${LONG}ab.x.com xn--${LONG}.com x.xn--${LONG}`,
  `x.xn--${'b'.repeat(59)} x.xn--${'b'.repeat(60)} x.xn--ab-c/d`,
  `ftp://${'u'.repeat(50)}@x.com/a.com ftp://${'u'.repeat(51)}@x.com/a.com`,
  `mailto:${'m'.repeat(64)}@x.com mailto:${'m'.repeat(65)}@x.com`,
  'x.co/('.repeat(300),
  'a.com '.repeat(50),
];

test('links', () => {
  const random = new Random(41);
  const short = ['x.co', '/', '(', ')', '[', ']', '{', '}', ' ', 'a', '.', '"', "'", ':', '-', '!'];
  const texts = [
    ...WRITTEN,
    // Every way brackets and quotes can pair up after an address.
    ...short.flatMap((a) => short.flatMap((b) => short.map((c) => `x.co/${a}${b}${c}`))),
    ...Array.from({ length: 6000 }, () => random.list(1, 9, () => random.pick(PIECES)).join('')),
  ];
  const say = (links: FoundLink[]) => links.map((l) => [l.start, l.end, l.text, l.href]);
  golden('domain', 'links', texts, (text) => ({
    all: say(findLinks(text)),
    explicit: say(explicitUrls(text)),
  }));
});
