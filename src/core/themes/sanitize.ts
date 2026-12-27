/**
 * Privacy guard for user-supplied CSS (Custom CSS, imported themes).
 *
 * Any CSS fetch to a third party is a beacon: it tells that server when you
 * use Snowdrop, and attribute selectors or `unicode-range` can even leak what
 * is on screen. So every statement or declaration that references a resource
 * (`url(`, `src(`, `image-set(`, `image(`, `cross-fade(`, `element(`) is
 * removed unless all its targets are inline (`data:` / `blob:`), and `@import`
 * is removed whatever it imports (the imported sheet is never sanitised, so
 * not even a `data:` sheet can be trusted). A target that is a `var()` counts
 * as remote: the custom property could hold anything.
 *
 * The CSS is tokenised once (strings, comments, escapes, `url(` tokens,
 * functions) and the same token stream is used to split it into statements
 * and to judge each one, so what is judged is what the browser will read: a
 * `/*` inside a string hides nothing, a string inside `image-set(` is a
 * target, and `@\69mport`, `https\3a //` or `@import/**\/url()` are decoded
 * before they are compared. The statements that survive are emitted as
 * written. The production Content-Security-Policy meta tag
 * (`devserver/csp.ts`, added to built pages) is the second line of defence.
 */

export interface SanitizedCss {
  css: string;
  /** Normalised snippets of what was removed (for "Removed N remote references"). */
  removed: string[];
}

const HEX = /^[0-9a-f]$/iu;

/** Decodes CSS escapes (`\69`, `\3a `, `\:`, escaped newlines). */
export function cssUnescape(input: string): string {
  let out = '';
  for (let i = 0; i < input.length; i++) {
    const ch = input.charAt(i);
    if (ch !== '\\') {
      out += ch;
      continue;
    }
    const next = input.charAt(i + 1);
    if (next === '') break;
    if (next === '\n') {
      i++;
      continue;
    }
    if (HEX.test(next)) {
      let hex = '';
      let j = i + 1;
      while (j < input.length && hex.length < 6 && HEX.test(input.charAt(j)))
        hex += input.charAt(j++);
      // One whitespace after a hex escape belongs to the escape.
      if (/\s/u.test(input.charAt(j))) j++;
      const code = parseInt(hex, 16);
      out += code === 0 || code > 0x10ffff ? '�' : String.fromCodePoint(code);
      i = j - 1;
      continue;
    }
    out += next;
    i++;
  }
  return out;
}

interface Token {
  /**
   * `func` is `name(`, `at` is `@name`, `url` an unquoted `url(...)` token,
   * `string` a quoted string, `punct` one of `{ ; }`.
   */
  kind: 'comment' | 'string' | 'url' | 'func' | 'at' | 'open' | 'close' | 'punct' | 'other';
  /** Unescaped, lower-cased name (func, at), unescaped value (string, url) or the character. */
  text: string;
  start: number;
  end: number;
}

const isIdentChar = (ch: string) => /^[\w-]$/u.test(ch) || ch.charCodeAt(0) >= 0x80;
const isSpace = (ch: string) =>
  ch === ' ' || ch === '\t' || ch === '\n' || ch === '\r' || ch === '\f';

const isNewline = (ch: string) => ch === '\n' || ch === '\r' || ch === '\f';
/** Does the backslash at `i` start an escape? Not before a newline, nor at the very end. */
const startsEscape = (css: string, i: number) =>
  css.charAt(i) === '\\' && css.charAt(i + 1) !== '' && !isNewline(css.charAt(i + 1));

/** End (exclusive) of the escape starting at the backslash at `i`. */
function escapeEnd(css: string, i: number): number {
  const next = css.charAt(i + 1);
  if (!HEX.test(next)) return i + 2;
  let j = i + 1;
  while (j < css.length && j - i - 1 < 6 && HEX.test(css.charAt(j))) j++;
  return isSpace(css.charAt(j)) ? j + 1 : j;
}

/** End (exclusive) of the identifier starting at `i`. */
function identEnd(css: string, i: number): number {
  let j = i;
  while (j < css.length) {
    const ch = css.charAt(j);
    if (startsEscape(css, j)) j = escapeEnd(css, j);
    else if (isIdentChar(ch)) j++;
    else break;
  }
  return j;
}

function tokenise(css: string): Token[] {
  const out: Token[] = [];
  let i = 0;
  while (i < css.length) {
    const ch = css.charAt(i);
    const start = i;
    if (isSpace(ch)) {
      i++;
    } else if (ch === '/' && css.charAt(i + 1) === '*') {
      const close = css.indexOf('*/', i + 2);
      i = close === -1 ? css.length : close + 2;
      out.push({ kind: 'comment', text: '', start, end: i });
    } else if (ch === '"' || ch === "'") {
      i++;
      while (i < css.length && css.charAt(i) !== ch && !isNewline(css.charAt(i))) {
        // An escaped CRLF is one newline.
        if (css.startsWith('\\\r\n', i)) i += 3;
        else i += css.charAt(i) === '\\' ? 2 : 1;
      }
      const raw = css.slice(start + 1, Math.min(i, css.length));
      // The closing quote belongs to the token; an unescaped newline does not.
      if (css.charAt(i) === ch) i++;
      i = Math.min(i, css.length);
      out.push({ kind: 'string', text: cssUnescape(raw), start, end: i });
    } else if (ch === '@' && (isIdentChar(css.charAt(i + 1)) || css.charAt(i + 1) === '\\')) {
      i = identEnd(css, i + 1);
      out.push({
        kind: 'at',
        text: cssUnescape(css.slice(start + 1, i)).toLowerCase(),
        start,
        end: i,
      });
    } else if (isIdentChar(ch) || startsEscape(css, i)) {
      i = identEnd(css, i);
      const name = cssUnescape(css.slice(start, i)).toLowerCase();
      if (css.charAt(i) !== '(') {
        out.push({ kind: 'other', text: name, start, end: i });
        continue;
      }
      let k = i + 1;
      if (name === 'url') {
        while (isSpace(css.charAt(k))) k++;
        const q = css.charAt(k);
        if (q !== '"' && q !== "'") {
          // An unquoted url token runs to the first unescaped `)` (or the end).
          let j = k;
          while (j < css.length && css.charAt(j) !== ')') j += css.charAt(j) === '\\' ? 2 : 1;
          const value = cssUnescape(css.slice(k, Math.min(j, css.length))).trim();
          // A quote or `(` inside makes it a bad url the browser drops: never inline.
          const bad = /["'(]/u.test(value);
          i = Math.min(j + 1, css.length);
          out.push({ kind: 'url', text: bad ? `bad:${value}` : value, start, end: i });
          continue;
        }
      }
      i++;
      out.push({ kind: 'func', text: name, start, end: i });
    } else {
      i++;
      const kind =
        ch === '(' ? 'open' : ch === ')' ? 'close' : '{;}'.includes(ch) ? 'punct' : 'other';
      out.push({ kind, text: ch, start, end: i });
    }
  }
  return out;
}

const INLINE = /^(data|blob):/u;
/** Functions that fetch (vendor prefixes are dropped before the lookup). */
const RESOURCE_FUNCTIONS = new Set(['url', 'image-set', 'src', 'image', 'cross-fade', 'element']);
/** Functions whose value is not known when the CSS is read. */
const UNKNOWN_FUNCTIONS = new Set(['var', 'attr']);

const unprefixed = (name: string) => name.replace(/^-[a-z]+-/u, '');

/** True when the statement (a slice of the token stream) fetches nothing remote. */
function isSafe(tokens: readonly Token[]): boolean {
  // One entry per open parenthesis: is it a resource function?
  const stack: boolean[] = [];
  const inResource = () => stack.some(Boolean);
  let resource = false;
  const targets: string[] = [];
  for (const t of tokens) {
    switch (t.kind) {
      case 'at':
        // Nothing a user's CSS imports can be safe, data URLs included.
        if (t.text === 'import') return false;
        break;
      case 'func': {
        const name = unprefixed(t.text);
        const isResource = RESOURCE_FUNCTIONS.has(name);
        if (isResource) resource = true;
        if (inResource() && UNKNOWN_FUNCTIONS.has(name)) targets.push('var(');
        stack.push(isResource);
        break;
      }
      case 'open':
        stack.push(false);
        break;
      case 'close':
        stack.pop();
        break;
      case 'url':
        resource = true;
        targets.push(t.text.toLowerCase());
        break;
      case 'string':
        // Any string inside a resource function is a target.
        if (inResource()) targets.push(t.text.trim().toLowerCase());
        break;
      default:
    }
  }
  return !resource || (targets.length > 0 && targets.every((target) => INLINE.test(target)));
}

interface Chunk {
  /** The statement as written. */
  text: string;
  /** Lower-cased, comment-free, unescaped text (for the removed list). */
  normalised: string;
  tokens: Token[];
  /** What ended the chunk: '{' (a prelude), ';', '}' or '' (end of input). */
  end: '{' | ';' | '}' | '';
}

/** Splits CSS into statements at `{`, `;` and `}` outside strings, comments and parentheses. */
function chunks(css: string): Chunk[] {
  const out: Chunk[] = [];
  let start = 0;
  let from = 0;
  // `url(data:image/png;base64,…)` contains a `;` that doesn't end anything.
  let parens = 0;
  const tokens = tokenise(css);
  const push = (end: number, last: Chunk['end'], upTo: number) => {
    const own = tokens.slice(from, upTo);
    let plain = '';
    let pos = start;
    for (const t of own) {
      if (t.kind !== 'comment') continue;
      plain += css.slice(pos, t.start);
      pos = t.end;
    }
    plain += css.slice(pos, end);
    out.push({
      text: css.slice(start, end),
      normalised: cssUnescape(plain).toLowerCase(),
      tokens: own,
      end: last,
    });
    start = end;
    from = upTo;
  };
  tokens.forEach((t, idx) => {
    if (t.kind === 'open' || t.kind === 'func') parens++;
    else if (t.kind === 'close') parens = Math.max(0, parens - 1);
    else if (t.kind === 'punct' && !(t.text === ';' && parens > 0)) {
      parens = 0;
      push(t.end, t.text as Chunk['end'], idx + 1);
    }
  });
  if (start < css.length) push(css.length, '', tokens.length);
  return out;
}

export function sanitizeUserCss(input: string): SanitizedCss {
  const removed: string[] = [];
  let css = '';
  // Depth of a removed block being skipped (its prelude referenced a resource).
  let skipping = 0;
  for (const chunk of chunks(input)) {
    if (skipping > 0) {
      if (chunk.end === '{') skipping++;
      else if (chunk.end === '}') skipping--;
      continue;
    }
    if (isSafe(chunk.tokens)) {
      css += chunk.text;
      continue;
    }
    removed.push(chunk.normalised.replace(/\s+/gu, ' ').trim().slice(0, 120));
    if (chunk.end === '{') skipping = 1;
    // Keep a closing brace so the surrounding block stays balanced.
    else if (chunk.end === '}') css += '}';
  }
  return { css, removed };
}

/** Plain-language summary for the UI, or null when nothing was removed. */
export function removedSummary(removed: readonly string[]): string | null {
  if (removed.length === 0) return null;
  return `Removed ${removed.length} remote reference${removed.length === 1 ? '' : 's'}`;
}
