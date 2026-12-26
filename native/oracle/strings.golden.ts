import { test } from 'vitest';
import {
  attachMentions,
  capBody,
  capMessage,
  displayedText,
  foldedTerms,
  foldText,
  foldWithMap,
  MAX_BODY_BYTES,
  mentionsContact,
  mentionsOf,
  messageSummary,
  TEXT_STYLES,
  type BodyRange,
  type Message,
} from '@/core/domain';
import { isReactionEmoji } from '@/core/lib/reactionEmoji';
import {
  graphemes,
  stripBidiControls,
  stripInvisible,
  truncateToLimits,
  utf8Length,
} from '@/core/lib/text';
import { maybe, message, PEOPLE, range } from './fixtures';
import { golden, Random } from './golden';

const ch = (...codes: number[]) => String.fromCodePoint(...codes);

const PIECES = [
  ...['a', 'B', 'word', ' ', '  ', '\n', '\r\n', '\t', '7', '#', '*', '.', 'ǅ', 'ß', 'İ', 'I', 'Σ'],
  ...['é', 'É', 'e\u0301', '\u0301', 'Å', 'Ω', 'ﬁ', 'Ｆ', '한', 'が', 'か', 'का', 'می', 'ש', '山'],
  ...['👍', '🏽', '👨', '👩', '👧', '🏳', '🌈', '❤', '🇫', '🇮', '©', '1️⃣', '⃣', '️', '𝒳', '😀'],
  ...['\u200c', '\u200d', '\u200b', '\u2060', '\u2064', '\u206a', '\ufeff', '\u3164', '\u115f'],
  ...['\u1160', '\u180e', '\uffa0', '\u17b4', '\u17b5', '\u061c', '\u200e', '\u200f', '\u202a'],
  ...['\u202e', '\u2066', '\u2069', '\u0085', '\u00a0', '\u3000', '\u2028', '\u1680', '￼'],
  ...['\u0600', '\u0903', '\u0e33', 'ᄀ', 'ᅡ', 'ᆨ', '\u0000', '\u001f', 'क', '्', 'ष', '-'],
  ...[ch(0xe0067), ch(0xe007f), ch(0x1f3f4)],
];

const WRITTEN = [
  '',
  'a\u202Eb\u200Bc\u2060d\uFEFFe\u3164f\u115Fg\u1160h\uFFA0i\u2064j',
  '👨\u200D👩\u200D👧',
  '🏳️\u200D🌈',
  'ab\u200Dcd',
  '\u200D',
  'x\u200D',
  '\u200Dx',
  'می\u200Cخواهم',
  ' \u200C ',
  '👨\u200B\u200D👩',
  'a\u200C\u200Cb',
  'Ana López 山田 שלום',
  'a👍🏽e\u0301',
  'Café',
  'RÉSUMÉ',
  'Ångström',
  '東京タワー',
  '  Café   LUNCH ',
  'ÀΣ ΟΔΟΣ',
];

/** The inclusive runs of code points for which `is` holds. */
function runs(is: (c: string) => boolean): [number, number][] {
  const out: [number, number][] = [];
  for (let cp = 0; cp <= 0x10ffff; cp++) {
    if ((cp >= 0xd800 && cp <= 0xdfff) || !is(ch(cp))) continue;
    const last = out[out.length - 1];
    if (last && last[1] === cp - 1) last[1] = cp;
    else out.push([cp, cp]);
  }
  return out;
}

test('text', { timeout: 120_000 }, () => {
  const random = new Random(20);
  const texts = [
    ...WRITTEN,
    ...Array.from({ length: 1800 }, () => random.list(1, 9, () => random.pick(PIECES)).join('')),
  ];
  golden('domain', 'strip_bidi', texts, stripBidiControls);
  golden('domain', 'strip_invisible', texts, stripInvisible);
  golden('domain', 'graphemes', texts, graphemes);
  golden('domain', 'utf8_length', texts.slice(0, 200), utf8Length);
  const cuts = [
    ['abcdef', 100, 3],
    ['ééééé', 7, 100],
    ['a🙂🙂', 4, 100],
    ['👍🏽👍🏽', 100, 1],
    ['short', 100, 100],
    ['ab', 2, 2],
    ['ab', 0, 2],
    ['ab', 2, 0],
    ...texts.map((t) => [t, random.int(0, 24), random.int(0, 8)]),
  ] as [string, number, number][];
  golden('domain', 'truncate', cuts, ([t, b, g]) => truncateToLimits(t, b, g));
  const reactions = [
    ...['👍', '❤️', '❤', '👍🏽', '🇫🇮', '👨‍👩‍👧‍👦', '1️⃣', '1⃣', '#️⃣', '*⃣', 'a', '7', '7️', '#'],
    ...['👍👍', '👍 ', 'ok 👍', '\u200B', 'x'.repeat(100), '🇫', '🇫🇮🇫', '🏽', '👍a', '👍\u0301'],
    ...[`👍${'\u200D👍'.repeat(32)}`, `👍${'\u200D👍'.repeat(10)}`, `👍${'️'.repeat(30)}`],
    `👍${'️'.repeat(31)}`,
    ...texts,
    ...Array.from({ length: 1500 }, () => random.list(1, 3, () => random.pick(PIECES)).join('')),
  ];
  golden('domain', 'reaction_emoji', reactions, isReactionEmoji);
  golden('domain', 'reaction_emoji_runs', ['all'], () => runs(isReactionEmoji));
  golden('domain', 'strip_invisible_joiners', ['zwj', 'zwnj'], (which) => {
    const joiner = which === 'zwj' ? '\u200d' : '\u200c';
    return runs((c) => stripInvisible(c + joiner + c) === c + joiner + c);
  });

  golden('domain', 'fold', texts, foldText);
  golden('domain', 'fold_with_map', texts, foldWithMap);
  golden('domain', 'folded_terms', texts, foldedTerms);
  // Every code point that folding changes. Hangul syllables decompose by rule: a sample is enough.
  golden('domain', 'fold_table', ['all'], () => {
    const table: [number, string][] = [];
    for (let cp = 0; cp <= 0x10ffff; cp++) {
      if (cp >= 0xd800 && cp <= 0xdfff) continue;
      if (cp >= 0xac00 && cp <= 0xd7a3 && cp % 97 !== 0) continue;
      const c = ch(cp);
      const out = foldText(c);
      if (out !== c) table.push([cp, out]);
    }
    return table;
  });
});

test('mentions and summaries', () => {
  const random = new Random(21);
  const bodies = ['', '￼', '￼ and ￼', 'hi ￼!', 'x￼y', '😀￼ ￼￼', 'plain'];
  const mentionRange = (): BodyRange =>
    random.chance(0.7)
      ? { start: random.int(-1, 8), length: random.int(0, 3), mentionId: random.pick(PEOPLE) }
      : { start: random.int(0, 8), length: random.int(0, 3), style: random.pick(TEXT_STYLES) };
  const attach = Array.from({ length: 500 }, () => ({
    body: random.pick(bodies),
    ranges: random.list(0, 4, mentionRange),
    ids: random.list(0, 4, () => random.pick(PEOPLE)),
  }));
  golden('domain', 'attach_mentions', attach, (it) => attachMentions(it.body, it.ranges, it.ids));
  const messages = [
    ...Array.from({ length: 600 }, () => {
      const m = message(random);
      m.body = random.pick([
        ...bodies,
        '',
        '',
        ' \n a \t b \ufeff',
        '\u202e',
        '\u0085 x',
        'a\u200fb',
      ]);
      m.ranges = random.list(0, 4, mentionRange);
      return m;
    }),
  ];
  golden('domain', 'mentions_of', messages, (m) => ({
    ids: mentionsOf(m),
    ana: mentionsContact(m, 'ana'),
  }));
  golden('domain', 'displayed_text', messages, (m) => ({
    plain: displayedText(m),
    named: displayedText(m, (id) => `N(${id})￼`),
  }));
  golden('domain', 'summary', messages, (m) => ({
    icon: messageSummary(m, (id) => ` ${id}\u202e  x`),
    bare: messageSummary(m, (id) => id, { icon: false }),
  }));
  golden(
    'domain',
    'summary_ranged',
    Array.from({ length: 400 }, () => {
      const m = message(random);
      m.body = random.pick(bodies);
      m.ranges = random.list(0, 4, () => range(random));
      return m;
    }),
    (m) => messageSummary(m, (id) => id),
  );
});

interface Long {
  /** The body is `unit` repeated `times`, between `lead` and `tail`. */
  lead: number;
  unit: string;
  times: number;
  tail: string;
  ranges: BodyRange[];
}

const build = (it: Long) => 'a'.repeat(it.lead) + it.unit.repeat(it.times) + it.tail;

test('body limit', () => {
  const random = new Random(22);
  const units = [
    'a',
    '€',
    '😀',
    'e\u0301',
    '👨‍👩‍👧',
    '🇸🇪',
    '🇸',
    '\r\n',
    'é',
    '\u0301',
    'क्ष',
    '\u200d👍',
  ];
  const long = (): Long => {
    const unit = random.pick(units);
    const size = utf8Length(unit);
    const lead = random.chance(0.5) ? MAX_BODY_BYTES - random.int(0, 40) : random.int(0, 9);
    const times = Math.ceil((MAX_BODY_BYTES - lead) / size) + random.int(-3, 40);
    const tail = random.pick(['', 'tail', '￼more']);
    const end = lead + unit.length * Math.max(0, times);
    const near = () =>
      Math.max(0, random.pick([end, lead, MAX_BODY_BYTES, 21_845]) + random.int(-60, 20));
    const ranges = random.list(0, 5, (): BodyRange => {
      const at = {
        start: random.chance(0.2) ? random.int(-2, 9) : near(),
        length: random.int(-1, 80),
      };
      return random.chance(0.4) ? { ...at, mentionId: 'ana' } : { ...at, style: 'bold' };
    });
    return { lead, unit, times: Math.max(0, times), tail, ranges };
  };
  const cases: Long[] = [
    { lead: MAX_BODY_BYTES, unit: 'a', times: 0, tail: '', ranges: [] },
    { lead: MAX_BODY_BYTES - 1, unit: '￼', times: 1, tail: 'more', ranges: [] },
    { lead: 1, unit: '\u0301', times: MAX_BODY_BYTES, tail: '', ranges: [] },
    { lead: 0, unit: '🇸', times: 17_000, tail: '', ranges: [] },
    { lead: 2, unit: '🇸', times: 17_000, tail: '', ranges: [] },
    { lead: 3, unit: '👨‍👩‍👧', times: 4000, tail: '', ranges: [] },
    // The window round the cut starting inside a surrogate pair, before marks or letters.
    ...[126, 127, 128].flatMap((marks) =>
      ['\u0301', '\u200d', 'a', '🇸'].map((mark) => ({
        lead: MAX_BODY_BYTES - 4 - marks * utf8Length(mark),
        unit: mark,
        times: 300,
        tail: '',
        ranges: [],
      })),
    ),
    ...[126, 127, 128].map((marks) => ({
      lead: 0,
      unit: 'a',
      times: 0,
      tail: 'a'.repeat(MAX_BODY_BYTES - 4 - marks * 2) + '😀' + '\u0301'.repeat(300),
      ranges: [],
    })),
    ...Array.from({ length: 250 }, long),
  ];
  // Answered as the length kept: the body is always a start of the one asked about.
  golden('domain', 'cap_body', cases, (it) => {
    const body = build(it);
    const out = capBody(body, it.ranges);
    if (!body.startsWith(out.body)) throw new Error('not a prefix');
    return { length: out.body.length, ranges: out.ranges };
  });
  const quoted = Array.from({ length: 80 }, () => {
    const short: Long = { lead: 3, unit: 'x', times: 1, tail: '', ranges: [range(random)] };
    const body = random.chance(0.5) ? long() : short;
    const quote = random.chance(0.8) ? (random.chance(0.5) ? long() : short) : null;
    return { body, quote, quoteRanges: random.chance(0.6) };
  });
  golden('domain', 'cap_message', quoted, (it) => {
    const m = message(new Random(5));
    m.body = build(it.body);
    m.ranges = it.body.ranges;
    delete m.quote;
    if (it.quote) {
      m.quote = { authorId: 'a', sentAt: 1, text: build(it.quote) };
      maybe(random, m.quote, 'ranges', () => it.quote!.ranges, it.quoteRanges ? 1 : 0);
    }
    const out: Message = capMessage(m);
    return {
      changed: out !== m,
      body: out.body.length,
      ranges: out.ranges,
      quote: out.quote ? { length: out.quote.text.length, ranges: out.quote.ranges ?? null } : null,
    };
  });
});
