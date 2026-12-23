/**
 * Finding web addresses in message text.
 *
 * Explicit `http(s)://` addresses are found by `explicitUrls`, which keeps a
 * closing bracket that matches an opening one inside the address
 * (`.../Foo_(bar)`) and drops one that closes surrounding prose
 * (`(see https://x.org)`). `findLinks` also picks up bare domains
 * (`example.com`, `www.example.com/path`) through linkify-it, as Signal
 * Desktop does. Link previews use `explicitUrls` only, so a bare domain
 * never triggers a fetch.
 */
import LinkifyIt from 'linkify-it';

export interface FoundLink {
  /** The text as typed. */
  text: string;
  /** Always http(s); a bare domain gets `https://`. */
  href: string;
  start: number;
  end: number;
}

/**
 * Bidi controls (zero-width and direction marks, embeddings, overrides,
 * isolates): they can reorder how an address is drawn, so an address never
 * contains one.
 */
const BIDI_CONTROLS = '\\u200B-\\u200F\\u202A-\\u202E\\u2066-\\u2069';
const EXPLICIT_URL = new RegExp(`\\bhttps?://[^\\s<>"'${BIDI_CONTROLS}]+`, 'giu');
const HAS_BIDI_CONTROL = new RegExp(`[${BIDI_CONTROLS}]`, 'u');
const TRAILING_PUNCTUATION = new Set([
  '.',
  ',',
  ';',
  ':',
  '!',
  '?',
  // Closing quotes and brackets and CJK punctuation that end a sentence around an address.
  '\u201D',
  '\u2019',
  '\u00BB',
  '\u300D',
  '\uFF09',
  '\u3002',
  '\u3001',
  '\u2026',
]);
const CLOSERS: Record<string, string> = { ')': '(', ']': '[', '}': '{' };

/**
 * Drops trailing punctuation and any closing bracket with no opener inside the
 * address. Brackets are counted once and the end walks back, so the cost is
 * linear however many closers trail the address.
 */
function trimUrl(raw: string): string {
  const open: Record<string, number> = Object.create(null) as Record<string, number>;
  const close: Record<string, number> = Object.create(null) as Record<string, number>;
  for (const [closer, opener] of Object.entries(CLOSERS)) {
    open[opener] = 0;
    close[closer] = 0;
  }
  for (let i = 0; i < raw.length; i++) {
    const c = raw[i] as string;
    if (c in open) (open[c] as number)++;
    else if (c in close) (close[c] as number)++;
  }
  let end = raw.length;
  while (end > 0) {
    const last = raw[end - 1] as string;
    const opener = CLOSERS[last];
    if (TRAILING_PUNCTUATION.has(last)) end--;
    else if (opener !== undefined && (close[last] as number) > (open[opener] as number)) {
      (close[last] as number)--;
      end--;
    } else break;
  }
  return raw.slice(0, end);
}

/** Explicit `http(s)://` addresses only, in order. */
export function explicitUrls(text: string): FoundLink[] {
  const found: FoundLink[] = [];
  for (const match of text.matchAll(EXPLICIT_URL)) {
    const url = trimUrl(match[0]);
    // A bare scheme with nothing after it is not an address.
    if (/^https?:\/\/$/iu.test(url)) continue;
    found.push({ text: url, href: url, start: match.index, end: match.index + url.length });
  }
  return found;
}

const linkify = new LinkifyIt({ fuzzyLink: true, fuzzyEmail: false, fuzzyIP: false });

const SPACE_OR_CONTROL = /[\p{Z}\p{Cc}]/u;
const OPENERS = /[([{]/u;
const CLOSER_OF: Record<string, string> = { '(': ')', '[': ']', '{': '}' };

/**
 * `text` with every opening bracket that nothing closes before the next space turned into its
 * closing one, offsets unchanged. An address ends at either just the same, but for an opener
 * linkify-it first reads on to the end looking for the closer, once per bracket: quadratic, and
 * seconds for 16 KiB of `x.co/(` on WebKitGTK.
 */
function closeUnclosed(text: string): string {
  if (!OPENERS.test(text)) return text;
  const chars = text.split('');
  const closed = new Set<string>();
  for (let i = chars.length - 1; i >= 0; i--) {
    const c = chars[i] as string;
    const opener = CLOSERS[c];
    if (opener !== undefined) closed.add(opener);
    else if (SPACE_OR_CONTROL.test(c)) closed.clear();
    else if (OPENERS.test(c) && !closed.has(c)) chars[i] = CLOSER_OF[c] as string;
  }
  return chars.join('');
}

/** Explicit addresses plus bare domains; mailto:, ftp: and the like stay plain text. */
export function findLinks(text: string): FoundLink[] {
  const found: FoundLink[] = [];
  let last = 0;
  const bareIn = (from: number, to: number) => {
    if (to <= from) return;
    const part = text.slice(from, to);
    for (const m of linkify.match(closeUnclosed(part)) ?? []) {
      const typed = part.slice(m.index, m.lastIndex);
      if (m.schema !== '' || HAS_BIDI_CONTROL.test(typed)) continue;
      found.push({
        text: typed,
        href: `https://${typed}`,
        start: from + m.index,
        end: from + m.lastIndex,
      });
    }
  };
  for (const url of explicitUrls(text)) {
    bareIn(last, url.start);
    found.push(url);
    last = url.end;
  }
  bareIn(last, text.length);
  return found;
}
