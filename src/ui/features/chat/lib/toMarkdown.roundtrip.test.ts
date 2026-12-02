import { describe, expect, it } from 'vitest';
import {
  MENTION_PLACEHOLDER,
  parseMarkdownToRanges,
  TEXT_STYLES,
  type BodyRange,
  type TextStyle,
} from '@/core/domain';
import { encodeMentions } from '../composer/mentionTokens';
import { toMarkdown } from './toMarkdown';

/** A small seeded generator: the same cases on every run. */
function rng(seed: number): () => number {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = s;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const PIECES = [
  'hello',
  'wor_ld',
  'a b',
  ' ',
  '  ',
  'x_y',
  '*',
  '~',
  '|',
  '||',
  '`',
  '``',
  '```',
  '\\',
  '(n)',
  '"q"',
  'https://en.wikipedia.org/wiki/Foo_bar',
  'https://x.com/~user/a*b|c',
  'http://a.b/c`d',
  '👨‍👩‍👧',
  '🇫🇷',
  'שלום',
  'مرحبا',
  '\n',
  'é',
  '.',
  ', ',
];

const NAME = 'Zed Qux';
const nameFor = () => NAME;

interface Case {
  body: string;
  ranges: BodyRange[];
}

/** Cut points that never fall inside a surrogate pair. */
function cutPoints(body: string): number[] {
  const out = [0];
  for (let i = 1; i < body.length; i++) {
    const hi = body.charCodeAt(i - 1);
    const lo = body.charCodeAt(i);
    if (!(hi >= 0xd800 && hi <= 0xdbff && lo >= 0xdc00 && lo <= 0xdfff)) out.push(i);
  }
  out.push(body.length);
  return out;
}

function makeCase(next: () => number): Case {
  const pick = <T>(list: readonly T[]): T => list[Math.floor(next() * list.length)] as T;
  let body = '';
  const mentions: number[] = [];
  const count = 2 + Math.floor(next() * 6);
  for (let i = 0; i < count; i++) {
    if (next() < 0.12) {
      mentions.push(body.length);
      body += MENTION_PLACEHOLDER;
      // The composer only turns a label into a mention at a word boundary.
      body += ' ';
    } else {
      body += pick(PIECES);
    }
    if (next() < 0.4) body += ' ';
  }
  const ranges: BodyRange[] = mentions.map((start) => ({
    start,
    length: 1,
    mentionId: 'zed',
  }));
  const cuts = cutPoints(body);
  const n = Math.floor(next() * 5);
  for (let i = 0; i < n; i++) {
    const a = pick(cuts);
    const b = pick(cuts);
    if (a === b) continue;
    ranges.push({ start: Math.min(a, b), length: Math.abs(a - b), style: pick(TEXT_STYLES) });
  }
  return { body, ranges };
}

type Coverage = Record<TextStyle, boolean[]>;

function coverageOf(length: number, ranges: readonly BodyRange[]): Coverage {
  const cov = {} as Coverage;
  for (const style of TEXT_STYLES) cov[style] = Array.from({ length }, () => false);
  for (const r of ranges) {
    if (r.style === undefined) continue;
    for (let i = r.start; i < r.start + r.length && i < length; i++) cov[r.style][i] = true;
  }
  return cov;
}

/** The label form of the body the editor would parse: a mention reads as its label. */
function roundTrip(c: Case): { body: string; ranges: BodyRange[] } {
  const md = toMarkdown(c.body, c.ranges, nameFor);
  const encoded = encodeMentions(
    md.text,
    md.mentions.map((m) => ({ id: m.id, label: m.label })),
  );
  const parsed = parseMarkdownToRanges(encoded.text);
  return { body: parsed.body, ranges: parsed.ranges };
}

const WS = /\s/u;

/** True when a style boundary falls inside a code run or a web address, or bold and italic cross. */
function isHard(c: Case): boolean {
  const len = c.body.length;
  const cov = coverageOf(len, c.ranges);
  const inside: boolean[] = Array.from({ length: len + 1 }, () => false);
  for (const m of c.body.matchAll(/https?:\/\/[^\s<>"`]+/giu)) {
    for (let i = m.index + 1; i < m.index + m[0].length; i++) inside[i] = true;
  }
  for (let i = 1; i < len; i++) if (cov.monospace[i] && cov.monospace[i - 1]) inside[i] = true;
  for (const style of TEXT_STYLES) {
    if (style === 'monospace') continue;
    for (let i = 1; i < len; i++) {
      if (cov[style][i] !== cov[style][i - 1] && inside[i]) return true;
    }
  }
  // Bold and italic that cross (neither contains the other).
  const nz = [...Array(len).keys()].filter((i) => !WS.test(c.body[i] as string));
  const runs = (style: TextStyle): [number, number][] => {
    const out: [number, number][] = [];
    let from = -1;
    nz.forEach((p, k) => {
      if (cov[style][p]) {
        if (from < 0) from = k;
      } else if (from >= 0) {
        out.push([from, k - 1]);
        from = -1;
      }
    });
    if (from >= 0) out.push([from, nz.length - 1]);
    return out;
  };
  for (const [a, b] of runs('bold'))
    for (const [x, y] of runs('italic'))
      if ((a < x && x <= b && b < y) || (x < a && a <= y && y < b)) return true;
  return false;
}

/**
 * Bold and italic that overlap without being the same run: `**` and `*` markers inside a word
 * are ambiguous there, so one of the two may be dropped (never a spoiler or code).
 */
function isTangled(c: Case): boolean {
  const cov = coverageOf(c.body.length, c.ranges);
  const only = (a: TextStyle, b: TextStyle) =>
    cov[a].some((on, i) => on && !cov[b][i] && !WS.test(c.body[i] as string));
  const both = cov.bold.some((on, i) => on && cov.italic[i]);
  return both && (only('bold', 'italic') || only('italic', 'bold'));
}

describe('markdown round trip (toMarkdown, then the parser)', () => {
  it('keeps the text, every style and every mention, on generated messages', () => {
    const next = rng(7);
    let exact = 0;
    for (let n = 0; n < 800; n++) {
      const c = makeCase(next);
      const hard = isHard(c);
      const tangled = isTangled(c);
      const back = roundTrip(c);
      const label = (s: string) => s;
      const note = JSON.stringify({
        body: c.body,
        ranges: c.ranges,
        md: toMarkdown(c.body, c.ranges, nameFor).text,
      });
      // Mentions come back as their placeholder (the editor attaches the ids again).
      expect(label(back.body), note).toBe(c.body);
      const before = coverageOf(c.body.length, c.ranges);
      const after = coverageOf(c.body.length, back.ranges);
      for (const style of TEXT_STYLES) {
        for (let i = 0; i < c.body.length; i++) {
          const ws = WS.test(c.body[i] as string);
          if (style !== 'monospace' && ws) continue;
          if (tangled && style !== 'spoiler' && style !== 'monospace') continue;
          if (hard) {
            // Never less: a spoiler above all stays hidden.
            if (before[style][i]) expect(after[style][i], `${style}@${i} ${note}`).toBe(true);
          } else {
            expect(after[style][i], `${style}@${i} ${note}`).toBe(before[style][i]);
          }
        }
      }
      if (!hard) exact++;
    }
    // The generator mostly makes expressible cases; the hard ones are checked for "never less".
    expect(exact).toBeGreaterThan(300);
  });

  it('keeps leading and trailing spaces, backticks and neighbours of code', () => {
    for (const code of [' a ', 'a``b', 'x```\ny', '`', ' ', '  ', '`a`', ' `a` ', 'a\n\nb\n']) {
      const body = `<${code}>`;
      const c: Case = { body, ranges: [{ start: 1, length: code.length, style: 'monospace' }] };
      const back = roundTrip(c);
      expect(back.body, JSON.stringify(code)).toBe(body);
      expect(back.ranges).toEqual(c.ranges);
    }
  });

  it('leaves web addresses with _ ~ * | untouched', () => {
    for (const url of [
      'https://en.wikipedia.org/wiki/Foo_bar',
      'https://x.com/~user',
      'https://x.com/a*b',
      'https://x.com/a|b',
    ]) {
      const c: Case = { body: `see ${url} now`, ranges: [] };
      expect(toMarkdown(c.body, c.ranges, nameFor).text).toBe(c.body);
      expect(roundTrip(c).body).toBe(c.body);
    }
  });

  it('keeps a spoiler under monospace, and widens one that cannot be expressed', () => {
    const c: Case = {
      body: 'secret1234',
      ranges: [
        { start: 0, length: 10, style: 'monospace' },
        { start: 0, length: 6, style: 'spoiler' },
      ],
    };
    const back = roundTrip(c);
    expect(back.ranges.some((r) => r.style === 'spoiler')).toBe(true);
    // Part of a web address cannot carry its own spoiler: the whole address does.
    const u: Case = {
      body: 'go https://a.b/secret_x now',
      ranges: [{ start: 14, length: 6, style: 'spoiler' }],
    };
    const ub = roundTrip(u);
    expect(ub.body).toBe(u.body);
    expect(ub.ranges).toContainEqual({ start: 3, length: 20, style: 'spoiler' });
  });

  it('partial words, overlaps and mentions in styles', () => {
    const body = `ab cdef ${MENTION_PLACEHOLDER} gh`;
    const cases: BodyRange[][] = [
      [{ start: 5, length: 2, style: 'spoiler' }],
      [{ start: 1, length: 3, style: 'strikethrough' }],
      [
        { start: 0, length: 5, style: 'bold' },
        { start: 3, length: 5, style: 'spoiler' },
      ],
      [
        { start: 4, length: 6, style: 'bold' },
        { start: 8, length: 1, mentionId: 'zed' },
      ],
    ];
    for (const ranges of cases) {
      const c: Case = { body, ranges: [...ranges, { start: 8, length: 1, mentionId: 'zed' }] };
      const back = roundTrip(c);
      expect(back.body).toBe(body);
      const before = coverageOf(body.length, c.ranges);
      const after = coverageOf(body.length, back.ranges);
      for (const style of TEXT_STYLES)
        for (let i = 0; i < body.length; i++)
          if (!WS.test(body[i] as string)) expect(after[style][i]).toBe(before[style][i]);
    }
  });
});
