import { describe, expect, it } from 'vitest';
import { attachmentIdsOf, isDeletableAttachmentId } from './attachmentIds';
import type { Attachment } from './types';

const att = (id: string): Attachment => ({ id, contentType: 'image/png' });

describe('attachmentIdsOf', () => {
  it('lists attachments, preview and emoji images, the sticker backup and the unshown files once each', () => {
    expect(
      attachmentIdsOf({
        attachments: [att('a.png'), att('')],
        previews: [{ url: 'https://example.com', image: att('p.png') }],
        customEmoji: [{ name: 'x', attachment: att('e.png') }],
        sticker: { packId: 'ab', stickerId: 1, backupAttachment: att('s.png') },
        unshownAttachmentIds: ['thumb.png', 'a.png', '', 'thumb.png', 'avatar.png'],
      }),
    ).toEqual(['a.png', 'p.png', 'e.png', 's.png', 'thumb.png', 'avatar.png']);
  });

  it('is empty for a message that holds none', () => {
    expect(attachmentIdsOf({ attachments: [] })).toEqual([]);
  });
});

describe('isDeletableAttachmentId', () => {
  it('accepts what the desktop shell accepts', () => {
    for (const id of ['a.png', 'k.ex t', 'Dr. House notes', 'x:y', '.hidden', 'ünï.png']) {
      expect(isDeletableAttachmentId(id), id).toBe(true);
    }
    expect(isDeletableAttachmentId('a'.repeat(512))).toBe(true);
  });

  it('refuses an empty id, a path, `..`, a control character and an id over 512 bytes', () => {
    const bad = ['', 'a/b', 'a\\b', '..', 'a..b', 'a\u0000b', 'a\nb', 'a\u007fb', 'a\u0085b'];
    for (const id of bad) expect(isDeletableAttachmentId(id), JSON.stringify(id)).toBe(false);
    expect(isDeletableAttachmentId('a'.repeat(513))).toBe(false);
    // 513 bytes in 257 characters.
    expect(isDeletableAttachmentId('é'.repeat(257))).toBe(false);
    expect(isDeletableAttachmentId('é'.repeat(256))).toBe(true);
  });
});
