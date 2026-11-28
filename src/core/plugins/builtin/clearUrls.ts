import { defineExtension } from '../types';
import { defineSettings } from '../settings';

/**
 * Tracking parameters that identify *you* (or the share event) rather than
 * the content. Trailing `*` is a prefix wildcard.
 */
export const DEFAULT_TRACKING_PARAMS: readonly string[] = [
  'utm_*',
  'fbclid',
  'gclid',
  'dclid',
  'gbraid',
  'wbraid',
  'msclkid',
  'yclid',
  'twclid',
  'ttclid',
  'igshid',
  'igsh',
  'mc_cid',
  'mc_eid',
  '_hsenc',
  '_hsmi',
  'mkt_tok',
  'ref_src',
  'ref_url',
  'si',
  'spm',
  'vero_id',
  'oly_enc_id',
  'oly_anon_id',
  'wickedid',
  'rb_clickid',
];

// Stop at whitespace and characters that can't end a URL in chat text.
const URL_PATTERN = /\bhttps?:\/\/[^\s<>"'`]+/giu;
const TRAILING_PUNCTUATION = /[.,!?;:)\]}'"]+$/u;

export function parseParamList(value: string): string[] {
  return value
    .split(/[\s,]+/u)
    .map((p) => p.trim().toLowerCase())
    .filter((p) => p.length > 0);
}

function matcher(patterns: readonly string[]): (name: string) => boolean {
  const exact = new Set(patterns.filter((p) => !p.endsWith('*')));
  const prefixes = patterns.filter((p) => p.endsWith('*')).map((p) => p.slice(0, -1));
  return (name) => {
    const lower = name.toLowerCase();
    return exact.has(lower) || prefixes.some((p) => lower.startsWith(p));
  };
}

const decodeName = (raw: string): string => {
  try {
    return decodeURIComponent(raw.replaceAll('+', ' '));
  } catch {
    return raw;
  }
};

/**
 * Removes tracking parameters from one URL; returns it unchanged if it can't be parsed. Only the
 * removed `key=value` pairs (and a `?` left empty) go: the rest of the URL stays exactly as typed.
 */
export function cleanUrl(url: string, extra: readonly string[] = []): string {
  try {
    new URL(url);
  } catch {
    return url;
  }
  const hash = url.indexOf('#');
  const fragment = hash === -1 ? '' : url.slice(hash);
  const head = hash === -1 ? url : url.slice(0, hash);
  const q = head.indexOf('?');
  if (q === -1) return url;
  const isTracking = matcher([...DEFAULT_TRACKING_PARAMS, ...extra]);
  const pairs = head.slice(q + 1).split('&');
  const kept = pairs.filter((pair) => !isTracking(decodeName(pair.split('=', 1)[0] ?? '')));
  if (kept.length === pairs.length) return url;
  const base = head.slice(0, q);
  return (kept.length > 0 ? `${base}?${kept.join('&')}` : base) + fragment;
}

function cleanPlain(text: string, extra: readonly string[]): string {
  return text.replace(URL_PATTERN, (match) => {
    const trailing = TRAILING_PUNCTUATION.exec(match)?.[0] ?? '';
    // Keep a closing paren that belongs to the URL (e.g. Wikipedia's "Foo_(bar)")
    // only when the URL itself has an unmatched "(".
    const core = match.slice(0, match.length - trailing.length);
    const count = (ch: string) => core.split(ch).length - 1;
    const balanced = trailing.startsWith(')') && count('(') > count(')') ? `${core})` : core;
    const rest = match.slice(balanced.length);
    return cleanUrl(balanced, extra) + rest;
  });
}

/**
 * Cleans every URL in a message body, preserving surrounding punctuation. URLs inside code spans
 * and fenced blocks (a run of backticks up to the next run of the same length) are left alone.
 */
export function stripTrackingParams(text: string, extra: readonly string[] = []): string {
  let out = '';
  let from = 0;
  let i = 0;
  while (i < text.length) {
    if (text[i] !== '`') {
      i++;
      continue;
    }
    let n = 1;
    while (text[i + n] === '`') n++;
    // The closing run is exactly as long as the opening one.
    let close = -1;
    for (let j = i + n; j < text.length;) {
      if (text[j] !== '`') {
        j++;
        continue;
      }
      let m = 1;
      while (text[j + m] === '`') m++;
      if (m === n) {
        close = j + m;
        break;
      }
      j += m;
    }
    if (close === -1) {
      i += n;
      continue;
    }
    out += cleanPlain(text.slice(from, i), extra) + text.slice(i, close);
    from = i = close;
  }
  return out + cleanPlain(text.slice(from), extra);
}

export const clearUrlsPlugin = defineExtension({
  id: 'clear-urls',
  name: 'Clear URLs',
  description: 'Strips tracking parameters (utm_*, fbclid, …) from links you send.',
  authors: ['snowdrop'],
  tags: ['privacy', 'messages'],
  enabledByDefault: true,
  settings: defineSettings({
    extraParams: {
      type: 'string',
      label: 'Extra parameters',
      description: 'Comma-separated names to strip as well. End with * to match a prefix.',
      default: '',
      placeholder: 'ref, source_*',
    },
  }),
  start(ctx) {
    ctx.send.addTransform((draft) => {
      const extra = parseParamList(ctx.settings.get('extraParams'));
      // The preview's link is cleaned the same way, so it still matches the link in the text.
      return {
        ...draft,
        text: stripTrackingParams(draft.text, extra),
        ...(draft.preview
          ? { preview: { ...draft.preview, url: cleanUrl(draft.preview.url, extra) } }
          : {}),
      };
    });
  },
});
