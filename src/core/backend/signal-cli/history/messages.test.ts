import { describe, expect, it } from 'vitest';
import { BackupDirectory } from './directory';
import { MAX_ATTACHMENTS, MAX_BODY_RANGES, MAX_REACTIONS_PER_MESSAGE } from '@/core/domain';
import { backupMessage } from './messages';

const SELF = '00000000-0000-0000-0000-000000000001';
const PEER = '00000000-0000-0000-0000-000000000002';
function directory() {
  const d = new BackupDirectory(SELF);
  d.add({ recipient: { id: '1', self: {} } });
  d.add({
    recipient: { id: '2', contact: { aci: 'AAAAAAAAAAAAAAAAAAAAAg==', profileGivenName: 'Ada' } },
  });
  d.add({ chat: { id: '3', recipientId: '2' } });
  return d;
}
const base = {
  chatId: '3',
  authorId: '2',
  dateSent: '1000',
  incoming: { dateReceived: '1200', read: true },
};
const convert = (item: Record<string, unknown>) =>
  backupMessage({ archiveId: 'snapshot', cursor: '10', item, directory: directory(), now: 5000 });

describe('phone-history messages', () => {
  // A sent time is the sender's own uint64, so anything can be in it; one such message must not
  // cost the whole chat its history.
  it('takes the receive time for a sent time no number can hold, and drops such a quote', () => {
    const huge = '18446744073709551615';
    const message = convert({
      ...base,
      dateSent: huge,
      standardMessage: {
        text: { body: 'still here' },
        quote: { targetSentTimestamp: huge, authorId: '1', text: { body: 'x' } },
        reactions: [{ authorId: '2', emoji: '👍', sentTimestamp: huge }],
      },
    });
    expect(message).toMatchObject({ body: 'still here', sentAt: 1200, receivedAt: 1200 });
    expect(message?.quote).toBeUndefined();
    expect(message?.reactions).toMatchObject([{ at: 5000 }]);
  });
  it('retains a downloadable full-text file when a message has a long-text attachment', () => {
    const message = convert({
      ...base,
      standardMessage: {
        text: { body: 'Preview' },
        longText: { contentType: 'text/plain', locatorInfo: { size: 9000, key: 'secret' } },
      },
    });
    expect(message?.body).toBe('Preview');
    expect(message?.attachments[0]).toMatchObject({
      id: 'history:snapshot:10:longText:0',
      fileName: 'message.txt',
      size: 9000,
    });
    expect(JSON.stringify(message)).not.toContain('secret');
  });
  it('decodes a link preview, its image riding the ordinary attachment path', () => {
    const message = convert({
      ...base,
      standardMessage: {
        text: { body: 'check this out' },
        linkPreview: [
          {
            url: 'https://example.com/a',
            title: 'A page',
            description: 'A description',
            image: { contentType: 'image/jpeg', width: 1200, height: 630 },
          },
          // No url: dropped, not crash the whole message.
          { title: 'No url' },
        ],
      },
    });
    expect(message?.previews).toEqual([
      {
        url: 'https://example.com/a',
        title: 'A page',
        description: 'A description',
        image: {
          id: 'history:snapshot:10:preview:0',
          contentType: 'image/jpeg',
          width: 1200,
          height: 630,
        },
      },
    ]);
  });

  it('keeps shared contact details, poll choices, and story reply text', () => {
    expect(
      convert({
        ...base,
        contactMessage: {
          contact: {
            name: { givenName: 'Ada', familyName: 'Lovelace' },
            number: [{ value: '+1234' }],
            email: [{ value: 'ada@example.test' }],
          },
        },
      })?.body,
    ).toBe('Shared a contact: Ada Lovelace\n+1234\nada@example.test');
    // A poll Signal wouldn't show (one option) stays an honest note.
    const bad = convert({
      ...base,
      poll: { question: 'When?', options: [{ option: 'Today' }], hasEnded: true },
    });
    expect(bad?.poll).toBeUndefined();
    expect(bad?.body).toContain('Poll: When?\n• Today\nPoll closed.');
    expect(
      convert({
        ...base,
        directStoryReplyMessage: {
          textReply: { text: { body: 'Nice photo', bodyRanges: [{ length: 4, style: 'BOLD' }] } },
        },
      }),
    ).toMatchObject({ body: 'Nice photo', ranges: [{ start: 0, length: 4, style: 'bold' }] });
  });

  it('maps sticker media to the domain sticker field, without its pack encryption key', () => {
    const sticker = convert({
      ...base,
      stickerMessage: {
        sticker: {
          packId: 'AQI=', // base64 of [0x01, 0x02]
          stickerId: 3,
          emoji: '🌸',
          packKey: 'secret-key',
          data: { contentType: 'image/webp', locatorInfo: { size: 12 } },
        },
      },
    });
    expect(sticker?.attachments).toEqual([]);
    expect(sticker?.body).toBe('');
    expect(sticker?.sticker).toMatchObject({ packId: '0102', stickerId: 3, emoji: '🌸' });
    expect(sticker?.sticker?.backupAttachment).toMatchObject({
      id: 'history:snapshot:10:sticker:0',
      contentType: 'image/webp',
      size: 12,
    });
    expect(JSON.stringify(sticker)).not.toContain('secret-key');
  });

  it('falls back to a plain note when a sticker has no usable pack/sticker id', () => {
    const sticker = convert({
      ...base,
      stickerMessage: { sticker: { emoji: '🌸' } },
    });
    expect(sticker?.sticker).toBeUndefined();
    expect(sticker?.body).toBe('🌸');
  });

  it('retains known chat updates as system rows and skips unknown update variants', () => {
    expect(
      convert({ ...base, updateMessage: { expirationTimerChange: { expiresInMs: '0' } } }),
    ).toMatchObject({ kind: 'system', systemText: 'Disappearing messages were turned off.' });
    expect(
      convert({
        ...base,
        updateMessage: { individualCall: { type: 'VIDEO_CALL', state: 'MISSED' } },
      })?.systemText,
    ).toBe('Missed video call.');
    expect(convert({ ...base, updateMessage: { futureUpdate: {} } })).toBeNull();
  });

  it('preserves active timers and leaves unstarted timers pending until read', () => {
    expect(
      convert({ ...base, expireStartDate: '4000', expiresInMs: '2000', standardMessage: {} }),
    ).toMatchObject({ expiresAt: 6000 });
    const pending = convert({ ...base, expiresInMs: '2000', standardMessage: {} });
    expect(pending).toMatchObject({ expiresAfterReadMs: 2000, historyCursor: 'snapshot:10' });
    expect(pending).not.toHaveProperty('expiresAt');
  });

  it('clamps a timer to what the protocol can carry, and replaces a zero sent time', () => {
    const huge = convert({ ...base, expiresInMs: '9000000000000000', standardMessage: {} });
    expect(huge?.expiresAfterReadMs).toBe(4_294_967_295 * 1000);
    const started = convert({
      ...base,
      expireStartDate: '4000',
      expiresInMs: '9000000000000000',
      standardMessage: {},
    });
    expect(started?.expiresAt).toBe(4000 + 4_294_967_295 * 1000);
    const zero = convert({ ...base, dateSent: '0', standardMessage: { text: { body: 'x' } } });
    expect(zero?.sentAt).toBe(1200);
  });

  it('caps body ranges from a hostile archive, keeping mentions', () => {
    const bodyRanges: Record<string, unknown>[] = Array.from({ length: 5000 }, (_, i) => ({
      start: i % 100,
      length: 1,
      style: 'BOLD',
    }));
    bodyRanges.push({ start: 0, length: 1, mentionAci: 'AAAAAAAAAAAAAAAAAAAAAg==' });
    const message = convert({
      ...base,
      standardMessage: { text: { body: 'x'.repeat(200), bodyRanges } },
    });
    expect(message?.ranges).toHaveLength(MAX_BODY_RANGES);
    expect(message?.ranges.some((r) => r.mentionId !== undefined)).toBe(true);
  });

  it('skips missing directional details and ignores invalid formatting spans', () => {
    expect(
      convert({ chatId: '3', authorId: '2', dateSent: '1000', standardMessage: {} }),
    ).toBeNull();
    const result = convert({
      ...base,
      standardMessage: {
        text: {
          body: 'hello',
          bodyRanges: [
            { length: 2, style: 'ITALIC' },
            { start: 4, length: 2, style: 'BOLD' },
            { start: -1, length: 1, style: 'BOLD' },
            { start: 0, length: 1, style: 'NONE' },
          ],
        },
      },
    });
    expect(result?.ranges).toEqual([{ start: 0, length: 2, style: 'italic' }]);
  });

  it('retains pending status without creating an outgoing send', () => {
    const result = convert({
      chatId: '3',
      authorId: '1',
      dateSent: '1000',
      outgoing: { sendStatus: [{ pending: {} }] },
      standardMessage: { text: { body: 'unsent' } },
    });
    expect(result).toMatchObject({ status: 'pending', body: 'unsent' });
    expect(result).not.toHaveProperty('nonce');
  });

  it('preserves original message identity after edits, with current text and formatting', () => {
    const result = convert({
      ...base,
      dateSent: '2000',
      revisions: [base],
      standardMessage: {
        text: { body: 'edited', bodyRanges: [{ start: 0, length: 6, style: 'BOLD' }] },
        reactions: [{ authorId: '1', emoji: '👍', sentTimestamp: '3000' }],
      },
    });
    expect(result).toMatchObject({
      id: `${PEER}:1000`,
      sentAt: 1000,
      receivedAt: 1200,
      body: 'edited',
      edits: 1,
      editedAt: 2000,
      ranges: [{ start: 0, length: 6, style: 'bold' }],
      reactions: [{ authorId: SELF, emoji: '👍', at: 3000 }],
    });
  });
  it('maps quote authors and attachment metadata without exposing locator keys', () => {
    const result = convert({
      ...base,
      standardMessage: {
        quote: { authorId: '1', targetSentTimestamp: '500', text: { body: 'quoted' } },
        attachments: [
          {
            pointer: {
              contentType: 'image/png',
              fileName: 'photo.png',
              width: 20,
              height: 10,
              locatorInfo: { size: 8, key: 'secret', transitCdnKey: 'cdn-key' },
            },
          },
        ],
      },
    });
    expect(result?.quote).toMatchObject({ authorId: SELF, sentAt: 500, text: 'quoted' });
    expect(result?.attachments[0]).toEqual({
      id: 'history:snapshot:10:attachment:0',
      contentType: 'image/png',
      fileName: 'photo.png',
      size: 8,
      width: 20,
      height: 10,
    });
    expect(JSON.stringify(result)).not.toContain('secret');
  });
  it('keeps the client uuid and the encrypted digest a synced attachment delete names it by', () => {
    const result = convert({
      ...base,
      standardMessage: {
        attachments: [
          {
            clientUuid: 'AQID',
            pointer: {
              contentType: 'image/png',
              locatorInfo: { size: 8, key: 'secret', encryptedDigest: 'BAUG' },
            },
          },
          {
            pointer: { contentType: 'image/png', locatorInfo: { size: 8, plaintextHash: 'HASH' } },
          },
        ],
      },
    });
    expect(result?.attachments[0]).toMatchObject({ clientUuid: 'AQID', digest: 'BAUG' });
    expect(result?.attachments[1]).not.toHaveProperty('clientUuid');
    expect(result?.attachments[1]).not.toHaveProperty('digest');
    expect(JSON.stringify(result)).not.toContain('secret');
  });
  it('carries the archive voice-message flag (by name or number) and ignores the other flags', () => {
    const pointer = { contentType: 'audio/aac', locatorInfo: { size: 8 } };
    const result = convert({
      ...base,
      standardMessage: {
        attachments: [
          { pointer, flag: 'VOICE_MESSAGE' },
          { pointer, flag: 1 },
          { pointer, flag: 'BORDERLESS' },
          { pointer, flag: 'NONE' },
          { pointer },
        ],
      },
    });
    expect(result?.attachments.map((a) => a.voiceNote)).toEqual([
      true,
      true,
      undefined,
      undefined,
      undefined,
    ]);
  });
  it('does not revive expired, deleted or view-once content', () => {
    expect(
      convert({
        ...base,
        expireStartDate: '1000',
        expiresInMs: '1000',
        standardMessage: { text: { body: 'expired' } },
      }),
    ).toBeNull();
    expect(
      convert({
        ...base,
        remoteDeletedMessage: {},
        revisions: [{ ...base, standardMessage: { text: { body: 'secret' } } }],
      }),
    ).toMatchObject({ deleted: true, body: '', attachments: [] });
    const once = convert({
      ...base,
      viewOnceMessage: { attachment: { pointer: { fileName: 'secret.png' } } },
    });
    expect(once?.attachments).toEqual([]);
    expect(once?.body).toContain('View-once');
    expect(JSON.stringify(once)).not.toContain('secret.png');
  });
  it('skips unknown future content and malformed references instead of inventing identities', () => {
    expect(convert({ ...base, futureMessage: {} })).toBeNull();
    expect(
      convert({ ...base, authorId: '999', standardMessage: { text: { body: 'unknown' } } }),
    ).toBeNull();
  });

  describe('polls', () => {
    const poll = {
      question: 'When?',
      allowMultiple: true,
      options: [
        {
          option: 'Today',
          votes: [
            { voterId: '2', voteCount: 2 },
            { voterId: '1', voteCount: 1 },
          ],
        },
        { option: 'Tomorrow', votes: [{ voterId: '2', voteCount: 2 }] },
        { option: 'Never' },
      ],
    };

    it("maps a poll with each voter's whole answer, in the domain poll field", () => {
      const message = convert({ ...base, poll });
      expect(message?.body).toBe('');
      expect(message?.poll).toEqual({
        question: 'When?',
        options: ['Today', 'Tomorrow', 'Never'],
        allowMultiple: true,
        votes: [
          { voterId: PEER, optionIndexes: [0, 1], voteCount: 2, at: 0 },
          { voterId: SELF, optionIndexes: [0], voteCount: 1, at: 0 },
        ],
      });
    });

    it('carries an ended poll, and keeps reactions on it', () => {
      const message = convert({
        ...base,
        poll: {
          ...poll,
          hasEnded: true,
          reactions: [{ authorId: '2', emoji: '👍', sentTimestamp: '1300' }],
        },
      });
      expect(message?.poll?.ended).toBe(true);
      expect(message?.reactions).toEqual([{ authorId: PEER, emoji: '👍', at: 1300 }]);
    });

    it('drops votes from people the archive cannot name, and several choices on a single-choice poll', () => {
      const message = convert({
        ...base,
        poll: {
          ...poll,
          allowMultiple: false,
          options: [
            { option: 'Today', votes: [{ voterId: '2', voteCount: 1 }, { voterId: '9' }] },
            { option: 'Tomorrow', votes: [{ voterId: '2', voteCount: 1 }] },
          ],
        },
      });
      expect(message?.poll?.votes).toEqual([]);
    });

    it("keeps the archive's poll-ended line as a system note", () => {
      const message = convert({
        ...base,
        updateMessage: { pollTerminate: { targetSentTimestamp: '1000', question: 'When?' } },
      });
      expect(message).toMatchObject({ kind: 'system', systemText: 'Poll closed.' });
    });
  });
});

describe('phone-history messages from other people', () => {
  const pointer = (i: number) => ({ pointer: { contentType: 'image/png', fileName: `f${i}.png` } });

  it('strips bidi controls from attachment, quote attachment and preview text', () => {
    const message = convert({
      ...base,
      standardMessage: {
        text: { body: 'x' },
        attachments: [{ pointer: { contentType: 'application/pdf', fileName: 'invoice‮fdp.exe' } }],
        quote: {
          targetSentTimestamp: '900',
          authorId: '2',
          text: { body: '' },
          attachments: [{ contentType: 'image/png', fileName: 'q⁧x.png' }],
        },
        linkPreview: [{ url: 'https://example.com/a', title: 'T‮itle', description: 'D⁦esc' }],
      },
    });
    expect(message?.attachments[0]?.fileName).toBe('invoicefdp.exe');
    expect(message?.quote?.attachments).toEqual([{ contentType: 'image/png', fileName: 'qx.png' }]);
    expect(message?.previews?.[0]).toMatchObject({ title: 'Title', description: 'Desc' });
    expect(JSON.stringify(message)).not.toMatch(/[‪-‮⁦-⁩]/u);
  });

  it('caps attachments, previews, quote attachments and reactions', () => {
    const message = convert({
      ...base,
      standardMessage: {
        text: { body: 'x' },
        attachments: Array.from({ length: 400 }, (_, i) => pointer(i)),
        linkPreview: Array.from({ length: 50 }, (_, i) => ({ url: `https://example.com/${i}` })),
        quote: {
          targetSentTimestamp: '900',
          authorId: '2',
          text: { body: 'q' },
          attachments: Array.from({ length: 30 }, () => ({ contentType: 'image/png' })),
        },
        reactions: Array.from({ length: 1500 }, (_, i) => ({
          authorId: '2',
          emoji: '👍',
          sentTimestamp: String(1000 + i),
        })),
      },
    });
    expect(message?.attachments).toHaveLength(MAX_ATTACHMENTS);
    expect(message?.previews).toEqual([{ url: 'https://example.com/0' }]);
    expect(message?.quote?.attachments).toHaveLength(1);
    expect(message?.reactions).toHaveLength(MAX_REACTIONS_PER_MESSAGE);
  });

  it('keeps only single-emoji reactions', () => {
    const message = convert({
      ...base,
      standardMessage: {
        text: { body: 'x' },
        reactions: ['FREE CRYPTO', '👍👍', 'x'.repeat(500), '', '❤️', '🇫🇮'].map((emoji) => ({
          authorId: '2',
          emoji,
          sentTimestamp: '1100',
        })),
      },
    });
    expect(message?.reactions.map((r) => r.emoji)).toEqual(['❤️', '🇫🇮']);
  });

  it('replaces a sent time beyond the Date range by the receive time, else now', () => {
    const huge = '9000000000000000';
    const received = convert({
      ...base,
      dateSent: huge,
      standardMessage: { text: { body: 'x' } },
    });
    expect(received?.sentAt).toBe(1200);
    expect(received?.receivedAt).toBe(1200);
    const neither = convert({
      ...base,
      dateSent: huge,
      incoming: { dateReceived: huge, read: true },
      standardMessage: { text: { body: 'x' } },
    });
    expect(neither?.sentAt).toBe(5000);
    expect(neither?.receivedAt).toBe(5000);
    const reaction = convert({
      ...base,
      standardMessage: {
        text: { body: 'x' },
        reactions: [{ authorId: '2', emoji: '👍', sentTimestamp: huge }],
      },
    });
    expect(reaction?.reactions[0]?.at).toBe(5000);
  });
});

describe('phone-history text longer than any Signal client sends', () => {
  const long = 'a'.repeat(64 * 1024 + 500);

  it('cuts the body and the quoted text, keeping ranges inside', () => {
    const message = convert({
      ...base,
      standardMessage: {
        text: { body: long, bodyRanges: [{ start: 64 * 1024 - 2, length: 100, style: 'BOLD' }] },
        quote: { targetSentTimestamp: '900', authorId: '1', text: { body: long } },
      },
    });
    expect(message?.body).toHaveLength(64 * 1024);
    expect(message?.ranges).toEqual([{ start: 64 * 1024 - 2, length: 2, style: 'bold' }]);
    expect(message?.quote?.text).toHaveLength(64 * 1024);
  });
});
