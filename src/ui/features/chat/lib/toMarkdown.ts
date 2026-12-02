/**
 * Message body + ranges → the markdown a user would type to produce it.
 * Used for "Copy as Markdown", to seed the inline editor and for forwarding, so
 * editing a formatted message round-trips through the same markdown → ranges parser.
 *
 * The text and every style on a non-space character come back as they were. What markdown
 * cannot say is widened, never dropped:
 * - a style that covers part of a code span or of a web address covers all of it (a spoiler
 *   above all stays hidden);
 * - bold and italic that cross each other become nested (the later one starts earlier);
 * - a style on the spaces at the edge of a range is not kept (markers cannot hug a space).
 * The result is checked against the parser; if it still does not read back the same, only
 * spoilers and code are kept (a spoiler then covers its whole span).
 */
import {
  cleanRanges,
  escapeMarkdown,
  MAX_BODY_RANGES,
  MENTION_PLACEHOLDER,
  parseMarkdownToRanges,
  toAtoms,
  type BodyRange,
  type TextStyle,
} from '@/core/domain';

export interface MarkdownMention {
  id: string;
  /** What the mention reads as in the text, e.g. "@Mira Okafor". */
  label: string;
}

export interface MarkdownResult {
  text: string;
  /** Mentions in document order (the composer turns them back into ranges). */
  mentions: MarkdownMention[];
}

const BOLD = 1;
const ITALIC = 2;
const STRIKE = 4;
const SPOILER = 8;
const MONO = 16;
const STYLE_BITS: Record<TextStyle, number> = {
  bold: BOLD,
  italic: ITALIC,
  strikethrough: STRIKE,
  spoiler: SPOILER,
  monospace: MONO,
};
/** Outer to inner when several open together and end at the same place. */
const OPEN_ORDER = [SPOILER, STRIKE, BOLD, ITALIC];
const MARKERS: Record<number, string> = {
  [BOLD]: '**',
  [ITALIC]: '*',
  [STRIKE]: '~~',
  [SPOILER]: '||',
};
const MARKUP_BITS = BOLD | ITALIC | STRIKE | SPOILER;

/** One UTF-16 unit of the text (a mention is one unit: its placeholder). */
interface Unit {
  ch: string;
  mask: number;
  mention?: MarkdownMention;
  /** Written as is: part of a web address the parser takes literally. */
  literal?: boolean;
}

const WS = /\s/u;
const isWord = (ch: string | undefined): boolean => ch !== undefined && /[\p{L}\p{N}]/u.test(ch);
const URL_TRAILING = /[.,!?;:'")\]}*_~|]+$/u;

function unitsOf(
  body: string,
  ranges: readonly BodyRange[],
  nameFor: (id: string) => string,
): Unit[] {
  const units: Unit[] = [];
  if (body === '') return units;
  for (const atom of toAtoms(body, cleanRanges(body, ranges, MAX_BODY_RANGES))) {
    let mask = 0;
    for (const style of atom.styles) mask |= STYLE_BITS[style];
    if (atom.mentionId !== undefined) {
      const mention = { id: atom.mentionId, label: `@${nameFor(atom.mentionId)}` };
      units.push({ ch: MENTION_PLACEHOLDER, mask, mention });
      continue;
    }
    for (const ch of body.slice(atom.start, atom.end).replaceAll(MENTION_PLACEHOLDER, ''))
      for (let i = 0; i < ch.length; i++) units.push({ ch: ch[i] as string, mask });
  }
  return units;
}

/** Sets `bits` on units [from, to). Returns whether anything changed. */
function fill(units: Unit[], from: number, to: number, bits: number): boolean {
  let changed = false;
  for (let i = from; i < to; i++) {
    const u = units[i] as Unit;
    if ((u.mask | bits) !== u.mask) {
      u.mask |= bits;
      changed = true;
    }
  }
  return changed;
}

/** A style that covers part of a run of units (a code span, a web address) covers all of it. */
function widenOver(units: Unit[], from: number, to: number): boolean {
  let any = 0;
  let all = MARKUP_BITS;
  for (let i = from; i < to; i++) {
    const m = (units[i] as Unit).mask;
    any |= m;
    all &= m;
  }
  return fill(units, from, to, any & MARKUP_BITS & ~all);
}

/** The runs the parser reads as one web address, found the way its tokenizer does. */
function findUrls(units: Unit[]): { start: number; end: number }[] {
  const text = units.map((u) => (u.mask & MONO ? '`' : u.ch)).join('');
  const out: { start: number; end: number }[] = [];
  let i = 0;
  while (i < text.length) {
    const c = text[i];
    if (
      (c === 'h' || c === 'H') &&
      /^https?:\/\//iu.test(text.slice(i, i + 8)) &&
      // The parser looks at the character before in the markdown: a marker there is not a letter.
      (!isWord(text[i - 1]) || (units[i] as Unit).mask !== units[i - 1]?.mask)
    ) {
      const raw = /^https?:\/\/[^\s<>"`\\]+/iu.exec(text.slice(i, i + 2048));
      if (raw) {
        const url = raw[0].replace(URL_TRAILING, '');
        out.push({ start: i, end: i + url.length });
        i += Math.max(url.length, 1);
        continue;
      }
    }
    i++;
  }
  return out;
}

/** Runs of consecutive non-space units that carry `bit`, as [first, last] positions in `nz`. */
function runsOf(units: Unit[], nz: readonly number[], bit: number): [number, number][] {
  const out: [number, number][] = [];
  let from = -1;
  nz.forEach((p, k) => {
    if ((units[p] as Unit).mask & bit) {
      if (from < 0) from = k;
    } else if (from >= 0) {
      out.push([from, k - 1]);
      from = -1;
    }
  });
  if (from >= 0) out.push([from, nz.length - 1]);
  return out;
}

/** Settles what cannot be written: see the file comment. */
function settle(units: Unit[]): void {
  for (let round = 0; round < 12; round++) {
    let changed = false;
    // Code spans.
    for (let i = 0; i < units.length;) {
      if (!((units[i] as Unit).mask & MONO)) {
        i++;
        continue;
      }
      let j = i;
      while (j < units.length && (units[j] as Unit).mask & MONO) j++;
      changed = widenOver(units, i, j) || changed;
      i = j;
    }
    // Web addresses.
    for (const url of findUrls(units)) changed = widenOver(units, url.start, url.end) || changed;
    // Bold and italic that cross share `*` and cannot be written as split pieces.
    const nz: number[] = [];
    units.forEach((u, p) => {
      if (u.mention || !WS.test(u.ch)) nz.push(p);
    });
    for (const [a, b] of runsOf(units, nz, BOLD)) {
      for (const [x, y] of runsOf(units, nz, ITALIC)) {
        if (a < x && x <= b && b < y)
          changed = fill(units, nz[a] as number, nz[x] as number, ITALIC) || changed;
        else if (x < a && a <= y && y < b)
          changed = fill(units, nz[x] as number, nz[a] as number, BOLD) || changed;
      }
    }
    if (!changed) return;
  }
}

interface Emitted {
  /** The markdown with each mention as its placeholder (what the parser will see). */
  checked: string;
  /** The markdown with each mention as its label. */
  text: string;
  mentions: MarkdownMention[];
}

function backtickRuns(text: string): Set<number> {
  const runs = new Set<number>();
  for (const m of text.matchAll(/`+/gu)) runs.add(m[0].length);
  return runs;
}

/** A code span (or fenced block) around `content`, written so the parser reads it back exactly. */
function codeSpan(content: string, label: string): string {
  const runs = backtickRuns(content);
  const multi = content.includes('\n');
  let n = 1;
  while (runs.has(n)) n++;
  if (multi || n >= 3) {
    if (n < 3) n = 3;
    while (runs.has(n)) n++;
    const fence = '`'.repeat(n);
    return `${fence}\n${label}\n${fence}`;
  }
  const fence = '`'.repeat(n);
  const edge = (c: string | undefined) => c === ' ' || c === '`';
  const pad = content.trim() !== '' && (edge(content[0]) || edge(content.at(-1)));
  return pad ? `${fence} ${label} ${fence}` : `${fence}${label}${fence}`;
}

function emit(units: readonly Unit[], zones: { start: number; end: number }[]): Emitted {
  const literal = new Set<number>();
  for (const z of zones) for (let i = z.start; i < z.end; i++) literal.add(i);

  // Tokens: a code run is one, anything else is a unit.
  interface Tok {
    mask: number;
    ws: boolean;
    checked: string;
    text: string;
    mentions: MarkdownMention[];
  }
  const toks: Tok[] = [];
  for (let i = 0; i < units.length;) {
    const u = units[i] as Unit;
    if (u.mask & MONO) {
      let j = i;
      while (j < units.length && (units[j] as Unit).mask & MONO) j++;
      const run = units.slice(i, j);
      const content = run.map((x) => x.ch).join('');
      const label = run.map((x) => x.mention?.label ?? x.ch).join('');
      const span = codeSpan(content, content);
      const at = span.indexOf(content);
      const withLabel = `${span.slice(0, at)}${label}${span.slice(at + content.length)}`;
      toks.push({
        mask: u.mask & MARKUP_BITS,
        ws: false,
        checked: span,
        text: withLabel,
        mentions: run.flatMap((x) => (x.mention ? [x.mention] : [])),
      });
      i = j;
      continue;
    }
    const piece = literal.has(i) || u.mention ? u.ch : escapeMarkdown(u.ch);
    toks.push({
      mask: u.mask & MARKUP_BITS,
      ws: !u.mention && WS.test(u.ch),
      checked: piece,
      text: u.mention ? u.mention.label : piece,
      mentions: u.mention ? [u.mention] : [],
    });
    i++;
  }

  const nz: number[] = [];
  toks.forEach((t, p) => {
    if (!t.ws) nz.push(p);
  });
  // End (as a position in nz) of the run of `bit` that starts at k.
  const endOf = (bit: number, k: number): number => {
    let e = k;
    while (e + 1 < nz.length && (toks[nz[e + 1] as number] as Tok).mask & bit) e++;
    return e;
  };

  let checked = '';
  let text = '';
  const mentions: MarkdownMention[] = [];
  const put = (t: Tok) => {
    checked += t.checked;
    text += t.text;
    mentions.push(...t.mentions);
  };
  const mark = (s: string) => {
    checked += s;
    text += s;
  };

  const first = nz[0] ?? toks.length;
  for (let p = 0; p < first; p++) put(toks[p] as Tok);
  const stack: { bit: number }[] = [];
  nz.forEach((p, k) => {
    const tok = toks[p] as Tok;
    const open = OPEN_ORDER.filter((b) => tok.mask & b && !stack.some((s) => s.bit === b))
      .map((bit, rank) => ({ bit, rank, end: endOf(bit, k) }))
      .sort((a, b) => b.end - a.end || a.rank - b.rank);
    for (const o of open) {
      mark(MARKERS[o.bit] as string);
      stack.push({ bit: o.bit });
    }
    put(tok);
    const next = nz[k + 1];
    const want = next === undefined ? 0 : (toks[next] as Tok).mask;
    const low = stack.findIndex((s) => !(want & s.bit));
    if (low >= 0)
      while (stack.length > low) mark(MARKERS[(stack.pop() as { bit: number }).bit] as string);
    for (let q = p + 1; q < (next ?? toks.length); q++) put(toks[q] as Tok);
  });
  return { checked, text, mentions };
}

/** Per style, the positions it covers: every position for code, non-space ones for the rest. */
function coverage(length: number, get: (i: number) => number, ws: (i: number) => boolean): string {
  let out = '';
  for (let i = 0; i < length; i++) {
    const m = get(i);
    out += m & MONO ? 'm' : '-';
    out += ws(i) ? '-' : String(m & MARKUP_BITS);
    out += ',';
  }
  return out;
}

function reads(units: readonly Unit[], e: Emitted): boolean {
  const parsed = parseMarkdownToRanges(e.checked);
  const body = units.map((u) => u.ch).join('');
  if (parsed.body !== body) return false;
  const bits = new Array<number>(body.length).fill(0);
  for (const r of parsed.ranges) {
    if (r.style === undefined) continue;
    for (let i = r.start; i < r.start + r.length; i++)
      bits[i] = (bits[i] ?? 0) | STYLE_BITS[r.style];
  }
  const isWs = (i: number) => WS.test(body[i] as string) && !(units[i] as Unit).mention;
  return (
    coverage(body.length, (i) => bits[i] ?? 0, isWs) ===
    coverage(body.length, (i) => (units[i] as Unit).mask, isWs)
  );
}

export function toMarkdown(
  body: string,
  ranges: readonly BodyRange[],
  nameFor: (id: string) => string,
): MarkdownResult {
  const base = unitsOf(body, ranges, nameFor);
  const attempt = (keep: number, spoilerSpan: boolean): { units: Unit[]; out: Emitted } => {
    const units = base.map((u) => ({ ...u, mask: u.mask & keep }));
    if (spoilerSpan) {
      const at = units.flatMap((u, i) => (u.mask & SPOILER ? [i] : []));
      if (at.length > 0) fill(units, at[0] as number, (at.at(-1) as number) + 1, SPOILER);
    }
    settle(units);
    const zones = findUrls(units);
    return { units, out: emit(units, zones) };
  };
  const all = MARKUP_BITS | MONO;
  // Keep as much as reads back: drop italic, then bold, then the rest, spoilers last.
  const tries: [number, boolean][] = [
    [all, false],
    [all & ~ITALIC, false],
    [all & ~BOLD, false],
    [all & ~(BOLD | ITALIC), false],
    [SPOILER | MONO, false],
    [SPOILER | MONO, true],
    [SPOILER, true],
  ];
  let last = attempt(MARKUP_BITS | MONO, false);
  for (const [keep, span] of tries) {
    last = attempt(keep, span);
    if (reads(last.units, last.out)) break;
  }
  return { text: last.out.text, mentions: last.out.mentions };
}
