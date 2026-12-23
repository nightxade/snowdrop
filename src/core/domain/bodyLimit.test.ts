import { describe, expect, it } from 'vitest';
import { capBody, capMessage, MAX_BODY_BYTES } from './bodyLimit';
import { makeMessage } from './testing';
import { MENTION_PLACEHOLDER } from './types';

const bytes = (s: string) => new TextEncoder().encode(s).length;

describe('capBody', () => {
  it('is Signal Desktop’s 64 KiB', () => {
    expect(MAX_BODY_BYTES).toBe(64 * 1024);
  });

  it('leaves a body at the limit exactly as it was', () => {
    const body = 'a'.repeat(MAX_BODY_BYTES);
    const ranges = [{ start: 0, length: body.length, style: 'bold' as const }];
    expect(capBody(body, ranges)).toEqual({ body, ranges });
    expect(capBody(body, ranges).ranges).toBe(ranges);
  });

  it('counts UTF-8 bytes, not characters', () => {
    // 3 bytes each.
    const { body } = capBody('€'.repeat(MAX_BODY_BYTES), []);
    expect(bytes(body)).toBe(MAX_BODY_BYTES - (MAX_BODY_BYTES % 3));
  });

  it('never cuts a surrogate pair, a combined letter or an emoji sequence apart', () => {
    for (const unit of ['😀', 'e\u0301', '👨‍👩‍👧', '🇸🇪']) {
      const lead = 'a'.repeat(MAX_BODY_BYTES - 2);
      expect(capBody(lead + unit + 'tail', []).body).toBe(lead);
    }
  });

  it('still keeps text when one character is longer than the limit', () => {
    const { body } = capBody('a' + '\u0301'.repeat(MAX_BODY_BYTES), []);
    expect(body.startsWith('a\u0301')).toBe(true);
    expect(bytes(body)).toBeLessThanOrEqual(MAX_BODY_BYTES);
    expect(bytes(body)).toBeGreaterThan(MAX_BODY_BYTES - 2);
  });

  it('clamps styles to what is left and drops ranges and mentions past the cut', () => {
    const body = 'a'.repeat(MAX_BODY_BYTES - 1) + MENTION_PLACEHOLDER + 'more';
    const out = capBody(body, [
      { start: 0, length: body.length, style: 'bold' },
      { start: MAX_BODY_BYTES - 1, length: 1, mentionId: 'gone' },
      { start: MAX_BODY_BYTES + 1, length: 2, style: 'italic' },
      { start: 3, length: 1, mentionId: 'kept' },
    ]);
    expect(out.body).toHaveLength(MAX_BODY_BYTES - 1);
    expect(out.ranges).toEqual([
      { start: 0, length: MAX_BODY_BYTES - 1, style: 'bold' },
      { start: 3, length: 1, mentionId: 'kept' },
    ]);
  });
});

describe('capMessage', () => {
  it('returns an ordinary message itself', () => {
    const message = makeMessage({ body: 'hi', quote: { authorId: 'a', sentAt: 1, text: 'x' } });
    expect(capMessage(message)).toBe(message);
  });

  it('caps the body and the quoted text', () => {
    const long = 'q'.repeat(MAX_BODY_BYTES + 10);
    const out = capMessage(
      makeMessage({
        body: long,
        quote: {
          authorId: 'a',
          sentAt: 1,
          text: long,
          ranges: [{ start: MAX_BODY_BYTES, length: 1, style: 'bold' }],
        },
      }),
    );
    expect(out.body).toHaveLength(MAX_BODY_BYTES);
    expect(out.quote?.text).toHaveLength(MAX_BODY_BYTES);
    expect(out.quote?.ranges).toEqual([]);
  });
});
