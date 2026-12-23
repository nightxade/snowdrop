/**
 * The most text one message may carry. Signal's own clients stop at 64 KiB
 * (Desktop's MAX_BODY_ATTACHMENT_BYTE_LENGTH), but nothing on the way here
 * enforces it, and a modified client can send far more. Text is cut where a
 * message enters the app (live, edit, phone history) and when a stored one is
 * read back, so nothing that draws or searches it ever sees more.
 */
import type { BodyRange, Message } from './types';

/** UTF-8 bytes. */
export const MAX_BODY_BYTES = 64 * 1024;

/** How far around the cut a character boundary is looked for. */
const WINDOW = 128;

const segmenter =
  typeof Intl !== 'undefined' && 'Segmenter' in Intl
    ? new Intl.Segmenter(undefined, { granularity: 'grapheme' })
    : null;

/** UTF-16 units of the longest run of whole code points within the limit. */
function fittingLength(text: string): number {
  // A UTF-16 unit is at most three bytes of UTF-8: nearly every message ends here.
  if (text.length * 3 <= MAX_BODY_BYTES) return text.length;
  let bytes = 0;
  let at = 0;
  while (at < text.length) {
    const cp = text.codePointAt(at) as number;
    bytes += cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
    if (bytes > MAX_BODY_BYTES) break;
    at += cp > 0xffff ? 2 : 1;
  }
  return at;
}

/**
 * `end`, moved back so it splits no user-perceived character. Only the text
 * around it is segmented; a "character" longer than that window is cut at
 * `end` as it is.
 */
function characterBoundary(text: string, end: number): number {
  if (!segmenter) return end;
  const from = Math.max(0, end - WINDOW);
  let boundary = 0;
  for (const { index } of segmenter.segment(text.slice(from, end + WINDOW))) {
    if (from + index > end) break;
    boundary = index;
  }
  return boundary > 0 ? from + boundary : end;
}

/**
 * `body` cut to the limit on a character boundary, its ranges kept inside it:
 * a style is shortened, a mention that no longer fits whole is dropped. Within
 * the limit, the same body and ranges come back.
 */
export function capBody<R extends readonly BodyRange[]>(
  body: string,
  ranges: R,
): { body: string; ranges: R | BodyRange[] } {
  const fits = fittingLength(body);
  if (fits === body.length) return { body, ranges };
  const end = characterBoundary(body, fits);
  return {
    body: body.slice(0, end),
    ranges: ranges.flatMap((r): BodyRange[] => {
      if (r.start >= end) return [];
      if (r.start + r.length <= end) return [r];
      return r.mentionId === undefined ? [{ ...r, length: end - r.start }] : [];
    }),
  };
}

/** The message with its body and quoted text capped; itself when both already are. */
export function capMessage(message: Message): Message {
  const own = capBody(message.body, message.ranges);
  const quote = message.quote;
  const quoted = quote ? capBody(quote.text, quote.ranges ?? []) : undefined;
  const quoteCut = quote !== undefined && quoted !== undefined && quoted.body !== quote.text;
  if (own.body === message.body && !quoteCut) return message;
  return {
    ...message,
    body: own.body,
    ranges: own.ranges,
    ...(quoteCut
      ? {
          quote: {
            ...quote,
            text: quoted.body,
            ...(quote.ranges ? { ranges: quoted.ranges } : {}),
          },
        }
      : {}),
  };
}
