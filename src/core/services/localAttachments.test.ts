import { describe, expect, it } from 'vitest';
import type { Attachment } from '@/core/domain';
import { keepOriginals } from './localAttachments';

const file = (contentType: string, size = 4) => ({
  fileName: 'f',
  contentType,
  data: new Blob([new Uint8Array(size)]),
});
const att = (id: string, url?: string): Attachment => ({
  id,
  contentType: 'x',
  ...(url ? { url } : {}),
});
const own = 'data:x;base64,AA==';

describe('keepOriginals', () => {
  it('marks displayable images and returns their bytes, leaving everything else alone', () => {
    const sent = [file('image/png'), file('image/svg+xml'), file('text/plain'), file('image/jpeg')];
    const out = keepOriginals([att('a'), att('b', own), att('c', own), att('d')], sent, true);
    expect(out.attachments.map((a) => a.original)).toEqual([true, undefined, undefined, true]);
    expect(out.media.map((m) => m.id)).toEqual(['a', 'd']);
  });

  it('keeps a file the transport has no copy of for us (no URL of its own, or only the local one)', () => {
    const sent = [file('audio/mpeg'), file('video/mp4'), file('image/heic'), file('text/plain')];
    const out = keepOriginals(
      [att('a'), att('b', 'blob:local'), att('c'), att('d', own)],
      sent,
      true,
    );
    expect(out.attachments.map((a) => a.original)).toEqual([true, true, true, undefined]);
    expect(out.media.map((m) => m.id)).toEqual(['a', 'b', 'c']);
  });

  it('keeps nothing when the transport did not acknowledge, or for an empty file', () => {
    expect(keepOriginals([att('a')], [file('image/png')], false).media).toEqual([]);
    expect(keepOriginals([att('a')], [file('image/png', 0)], true).media).toEqual([]);
  });

  it('is not fooled by a type with parameters or capitals', () => {
    expect(keepOriginals([att('a')], [file('Image/PNG; x=y')], true).media).toHaveLength(1);
  });
});
