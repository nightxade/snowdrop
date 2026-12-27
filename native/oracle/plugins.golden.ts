import { test } from 'vitest';
import { cleanUrl, keywordSpans, matchKeyword, stripTrackingParams } from '@/core/plugins/builtin';
import { parseParamList } from '@/core/plugins/builtin/clearUrls';
import { parseSlash } from '@/core/plugins/registries';
import { golden, Random } from './golden';

const random = new Random(41);

const HOSTS = ['https://a.b', 'http://x.io', 'HTTPS://Ex.Com', 'https://', 'http://[', 'ftp://a.b'];
const PATHS = ['', '/', '/c', '/Foo_(bar)', '/(x', '/x)', '/ä', '/a%20b'];
const NAMES = [
  ...['utm_source', 'UTM_x', 'utm%5Fx', 'fbclid', 'si', 'SI', 's+i', 'id', 'q', 'ref', 'source_1'],
  ...['%zz', '%', '', 'usi', 'si_', '%C3%A4', '%C3', '_hsenc'],
];
const VALUES = ['', '=', '=1', '=a%20b+c', '=x=y', '=%7e'];
const EXTRA = ['', 'ref, source_*', 'REF source_*', ' , ,', '*', 'ä', 'q\nid'];
const PROSE = [
  ...[
    ' ',
    '\n',
    '\u00a0',
    'see ',
    '(',
    ')',
    ').',
    '!',
    ', ',
    '"',
    "'",
    '<',
    '>',
    ']',
    '…',
    ';',
    'x',
  ],
  ...['_', 'é', '`', '`', '``', '```', '```\n', 'https://', 'http', 'h', '¯'],
];

const url = () => {
  const query = random.list(0, 4, () => random.pick(NAMES) + random.pick(VALUES)).join('&');
  const start = random.pick(HOSTS) + random.pick(PATHS);
  return `${start}${random.chance(0.85) ? '?' : ''}${query}${random.pick(['', '', '#top', '#a?si=1'])}`;
};

test('links', () => {
  const urls = random.list(700, 700, () => ({ text: url(), extra: random.pick(EXTRA) }));
  golden('plugins', 'urls', urls, ({ text, extra }) => cleanUrl(text, parseParamList(extra)));
  const texts = random.list(900, 900, () => ({
    text: random
      .list(1, 7, () => (random.chance(0.4) ? url() : random.pick(PROSE)))
      .join(random.pick(['', '', ' '])),
    extra: random.pick(EXTRA),
  }));
  golden('plugins', 'prose', texts, ({ text, extra }) =>
    stripTrackingParams(text, parseParamList(extra)),
  );
});

test('keywords', () => {
  const words = [
    ...[
      'deploy',
      'Deploy',
      'DEPLOY',
      'ed',
      're',
      'a',
      'aa',
      'c++',
      '.',
      'ÉT',
      'été',
      '1',
      '部',
      '部署',
    ],
    ...[
      '明天',
      'デプ',
      'ロイ',
      'ー',
      'ข้าว',
      'บ',
      'បាយ',
      'ລາວ',
      'မြန်',
      '안녕',
      '하',
      '𝒳',
      '👍',
      'Σ',
      'ς',
    ],
    ...['\u0301', '_', 'ß', '、', '々'],
  ];
  const text = (most: number) =>
    random.list(1, most, () => random.pick(words) + random.pick(['', '', ' ', '-', ', '])).join('');
  const inputs = random.list(1500, 1500, () => ({ text: text(8), keyword: text(2) }));
  golden('plugins', 'keyword_spans', inputs, ({ text, keyword }) => keywordSpans(text, keyword));
  const lists = random.list(400, 400, () => ({
    text: text(8),
    keywords: random.list(0, 4, () => text(1)).join(','),
  }));
  golden('plugins', 'keywords', lists, ({ text, keywords }) =>
    matchKeyword(text, keywords.split(',')),
  );
});

test('slash commands', () => {
  const pieces = ['/', '/', 'me', 'Shrug', ' ', '\n', '\u00a0', '1', '-', '_', 'é', 'a  b', '.'];
  const inputs = random.list(700, 700, () => random.list(1, 5, () => random.pick(pieces)).join(''));
  golden('plugins', 'slash', ['', '/', '/ME', ' /shrug hello there ', ...inputs], parseSlash);
});
