import { describe, expect, it } from 'vitest';
import { AVATAR_HUE_COUNT, avatarHueIndex, colorForId, initialsFor } from './color';
import { fuzzyFilter, fuzzyMatch, fuzzyScore } from './fuzzy';
import {
  asConversationId,
  directConversationId,
  groupConversationId,
  messageId,
  parseConversationId,
  parseMessageId,
  pendingMessageId,
  isPendingMessageId,
  systemMessageId,
} from './ids';
import { attachMentions, mentionsContact } from './mentions';
import {
  advanceStatus,
  applyDelete,
  applyEdit,
  applyReaction,
  applyRecipientReceipt,
  mergeDuplicate,
  mergeOutgoingCommit,
  mergeReceipts,
  summarizeReactions,
} from './messageOps';
import { makeMessage } from './testing';
import { MAX_REACTIONS_PER_MESSAGE } from './limits';
import {
  dayKey,
  formatClock,
  formatDayDivider,
  formatDuration,
  formatFullTimestamp,
  formatMessageTimestamp,
  formatRelative,
  formatRemaining,
} from './time';

describe('ids', () => {
  it('builds and parses conversation ids', () => {
    expect(directConversationId('abc')).toBe('dm:abc');
    expect(groupConversationId('Zm9v')).toBe('group:Zm9v');
    expect(parseConversationId('group:Zm9v')).toEqual({ kind: 'group', target: 'Zm9v' });
    expect(parseConversationId('dm:')).toBeNull();
    expect(asConversationId('nope')).toBeNull();
  });

  it('builds and parses message ids', () => {
    const id = messageId('aci-1', 1700000000000);
    expect(parseMessageId(id)).toEqual({ authorId: 'aci-1', sentAt: 1700000000000 });
    expect(isPendingMessageId(pendingMessageId('n'))).toBe(true);
    expect(isPendingMessageId(id)).toBe(false);
  });

  it('(regression) round-trips a system message id through parseMessageId', () => {
    const sys = systemMessageId('aci-1', 1700000000000, 'timer');
    expect(sys).toBe('aci-1:1700000000000:sys:timer');
    expect(parseMessageId(sys)).toEqual({ authorId: 'aci-1', sentAt: 1700000000000 });
  });
});

describe('colorForId', () => {
  it('is stable and within range', () => {
    expect(colorForId('alice')).toBe(colorForId('alice'));
    const seen = new Set<number>();
    for (let i = 0; i < 500; i++) {
      const idx = avatarHueIndex(`id-${i}`);
      expect(idx).toBeGreaterThanOrEqual(1);
      expect(idx).toBeLessThanOrEqual(AVATAR_HUE_COUNT);
      seen.add(idx);
    }
    expect(seen.size).toBe(AVATAR_HUE_COUNT);
    expect(colorForId('x')).toMatch(/^var\(--snowdrop-avatar-\d{1,2}\)$/u);
  });

  it('derives initials', () => {
    expect(initialsFor('Ines Okafor')).toBe('IO');
    expect(initialsFor('mira')).toBe('M');
    expect(initialsFor('  ')).toBe('?');
    expect(initialsFor('🎉 Party Crew')).toBe('🎉C');
  });
});

describe('fuzzy', () => {
  it('matches subsequences case- and accent-insensitively', () => {
    expect(fuzzyScore('clb', 'Climbing Club')).not.toBeNull();
    expect(fuzzyScore('lucia', 'Lucía Fenwick')).not.toBeNull();
    expect(fuzzyScore('xyz', 'Climbing Club')).toBeNull();
  });

  it('ranks exact > prefix > word-start > scattered', () => {
    const exact = fuzzyScore('work', 'work')!;
    const prefix = fuzzyScore('work', 'workshop')!;
    const wordStart = fuzzyScore('work', 'team work')!;
    const scattered = fuzzyScore('work', 'hwoarrk')!;
    expect(exact).toBeGreaterThan(prefix);
    expect(prefix).toBeGreaterThan(wordStart);
    expect(wordStart).toBeGreaterThan(scattered);
  });

  it('prefers word-start acronyms', () => {
    const ranked = fuzzyFilter('cc', ['Recycle centre', 'Climbing Club', 'accent'], (x) => x);
    expect(ranked[0]?.item).toBe('Climbing Club');
  });

  it('finds matches a greedy scan would miss', () => {
    expect(fuzzyMatch('ma', 'Emma Moss')?.indices).toEqual([2, 3]);
    expect(fuzzyMatch('bc', 'abc b')?.indices).toEqual([1, 2]);
    expect(fuzzyMatch('clb', 'Climbing Club')?.indices).toEqual([0, 1, 4]);
    // Consecutive letters beat jumping to a later word start.
    expect(fuzzyMatch('ar', 'Mark Rogers')?.indices).toEqual([1, 2]);
    expect(fuzzyMatch('team', 'Steam Team x')?.indices).toEqual([6, 7, 8, 9]);
  });

  it('returns UTF-16 indices for highlighting', () => {
    expect(fuzzyMatch('ab', '😀a b')?.indices).toEqual([2, 4]);
  });

  it('treats an empty query as a neutral match', () => {
    expect(fuzzyScore('  ', 'anything')).toBe(0);
  });
});

describe('time formatting (UTC)', () => {
  const ts = Date.UTC(2026, 8, 29, 14, 2);
  it('formats 12/24h clocks', () => {
    expect(formatClock(ts, { clock24h: true })).toBe('14:02');
    expect(formatClock(ts, { clock24h: false })).toBe('2:02 PM');
    expect(formatClock(Date.UTC(2026, 0, 1, 0, 5), { clock24h: false })).toBe('12:05 AM');
    expect(formatClock(Date.UTC(2026, 0, 1, 12, 0), { clock24h: false })).toBe('12:00 PM');
  });

  it('formats day dividers and full timestamps', () => {
    expect(formatDayDivider(ts, 'en-GB')).toBe('Tuesday, 29 September 2026');
    expect(formatFullTimestamp(ts, { clock24h: true }, 'en-GB')).toBe(
      'Tuesday, 29 September 2026 at 14:02',
    );
  });

  it('orders dates by the locale, not always day-first', () => {
    const now = Date.UTC(2026, 8, 29, 20, 0);
    expect(formatDayDivider(ts, 'en-US')).toBe('Tuesday, September 29, 2026');
    expect(formatFullTimestamp(ts, { clock24h: false }, 'en-US')).toBe(
      'Tuesday, September 29, 2026 at 2:02 PM',
    );
    expect(formatMessageTimestamp(ts - 3 * 86_400_000, now, { clock24h: true }, 'en-US')).toBe(
      '9/26/2026 14:02',
    );
    expect(formatRelative(ts, ts + 30 * 86_400_000, 'en-US')).toBe('Sep 29, 2026');
  });

  it('formats message timestamps relative to today', () => {
    const now = Date.UTC(2026, 8, 29, 20, 0);
    expect(formatMessageTimestamp(ts, now, { clock24h: true })).toBe('Today at 14:02');
    expect(formatMessageTimestamp(ts - 86_400_000, now, { clock24h: false })).toBe(
      'Yesterday at 2:02 PM',
    );
    expect(formatMessageTimestamp(ts - 3 * 86_400_000, now, { clock24h: true }, 'en-GB')).toBe(
      '26/09/2026 14:02',
    );
  });

  it('formats relative times', () => {
    expect(formatRelative(ts, ts + 10_000)).toBe('just now');
    expect(formatRelative(ts, ts + 3 * 60_000)).toBe('3m ago');
    expect(formatRelative(ts, ts + 2 * 3_600_000)).toBe('2h ago');
    expect(formatRelative(ts, ts + 4 * 86_400_000)).toBe('4d ago');
    // ICU versions differ on the en-GB short month: "Sep" or "Sept".
    expect(formatRelative(ts, ts + 30 * 86_400_000, 'en-GB')).toMatch(/^29 Sept? 2026$/);
  });

  it('formats durations', () => {
    expect(formatDuration(0)).toBe('Off');
    expect(formatDuration(604_800)).toBe('1 week');
    expect(formatDuration(3 * 86_400)).toBe('3 days');
    expect(formatDuration(30)).toBe('30 seconds');
    expect(formatDuration(90)).toBe('90 seconds');
  });

  it('says how long is left with the two largest units', () => {
    const s = 1000;
    expect(formatRemaining(30 * s)).toBe('30 seconds');
    expect(formatRemaining(60 * s)).toBe('1 minute');
    expect(formatRemaining(90 * s)).toBe('1 minute 30 seconds');
    expect(formatRemaining((2 * 3600 + 30 * 60 + 20) * s)).toBe('2 hours 30 minutes');
    expect(formatRemaining((3600 + 20) * s)).toBe('1 hour');
    expect(formatRemaining(8 * 86_400 * s)).toBe('1 week 1 day');
    expect(formatRemaining(0)).toBe('');
    expect(formatRemaining(-5)).toBe('');
    expect(formatRemaining(Number.NaN)).toBe('');
  });
});

describe('mentions', () => {
  it('pairs placeholders with ids in order', () => {
    const ranges = attachMentions('￼ and ￼', [{ start: 0, length: 3, style: 'bold' }], ['a', 'b']);
    expect(ranges).toEqual([
      { start: 0, length: 3, style: 'bold' },
      { start: 0, length: 1, mentionId: 'a' },
      { start: 6, length: 1, mentionId: 'b' },
    ]);
    expect(mentionsContact({ ranges }, 'b')).toBe(true);
  });
});

describe('time formatters with a value outside the Date range', () => {
  const opts = { clock24h: true };
  it.each([9e15, -9e15, Number.NaN, Number.POSITIVE_INFINITY])('never throw for %s', (bad) => {
    expect(formatClock(bad, opts)).toBe('');
    expect(dayKey(bad)).toBe('');
    expect(formatDayDivider(bad, 'en-GB')).toBe('');
    expect(formatFullTimestamp(bad, opts, 'en-GB')).toBe('');
    expect(formatMessageTimestamp(bad, 1_790_000_000_000, opts, 'en-GB')).toBe('');
    expect(formatMessageTimestamp(1_790_000_000_000, bad, opts, 'en-GB')).not.toBeUndefined();
    expect(formatRelative(bad, 1_790_000_000_000, 'en-GB')).toBe('');
    expect(formatRelative(1_790_000_000_000, bad, 'en-GB')).toBe('');
  });
});

describe('messageOps', () => {
  const r = (emoji: string, authorId: string, at = 0) => ({ emoji, authorId, at });

  it('replaces an author reaction and removes only a matching one', () => {
    let list = applyReaction([], r('👍', 'a'), false);
    list = applyReaction(list, r('❤️', 'a', 1), false);
    expect(list).toEqual([r('❤️', 'a', 1)]);
    expect(applyReaction(list, r('👍', 'a'), true)).toEqual(list);
    expect(applyReaction(list, r('❤️', 'a', 2), true)).toEqual([]);
  });

  it('ignores a reaction or removal older than the one already applied for that author', () => {
    const list = [r('👍', 'a', 20), r('❤️', 'b', 5)];
    // A replayed older reaction, and an older removal of the same emoji, change nothing.
    expect(applyReaction(list, r('❤️', 'a', 10), false)).toEqual(list);
    expect(applyReaction(list, r('👍', 'a', 10), true)).toEqual(list);
    // The same instant or later still applies.
    expect(applyReaction(list, r('❤️', 'a', 20), false)).toEqual([
      r('❤️', 'b', 5),
      r('❤️', 'a', 20),
    ]);
    expect(applyReaction(list, r('👍', 'a', 20), true)).toEqual([r('❤️', 'b', 5)]);
  });

  it('keeps at most MAX_REACTIONS_PER_MESSAGE reactions, but still lets a member change theirs', () => {
    const full = Array.from({ length: MAX_REACTIONS_PER_MESSAGE }, (_, i) => r('👍', `m${i}`));
    const added = applyReaction(full, r('👍', 'newcomer'), false);
    expect(added).toHaveLength(MAX_REACTIONS_PER_MESSAGE);
    expect(added.some((x) => x.authorId === 'newcomer')).toBe(false);
    const changed = applyReaction(full, r('❤️', 'm5', 9), false);
    expect(changed).toHaveLength(MAX_REACTIONS_PER_MESSAGE);
    expect(changed.find((x) => x.authorId === 'm5')?.emoji).toBe('❤️');
    expect(applyReaction(full, r('👍', 'm5'), true)).toHaveLength(MAX_REACTIONS_PER_MESSAGE - 1);
  });

  it('never downgrades status', () => {
    expect(advanceStatus('read', 'delivered')).toBe('read');
    expect(advanceStatus('sent', 'delivered')).toBe('delivered');
    expect(advanceStatus('failed', 'sent')).toBe('sent');
  });

  it('records a recipient receipt, never downgrading a recipient already read', () => {
    let receipts = applyRecipientReceipt(undefined, 'alice', 'delivered', 100);
    expect(receipts).toEqual({ alice: { status: 'delivered', at: 100 } });
    receipts = applyRecipientReceipt(receipts, 'alice', 'read', 200);
    expect(receipts).toEqual({ alice: { status: 'read', at: 200 } });
    // Out of order: a stale "delivered" behind the "read" already recorded is dropped.
    receipts = applyRecipientReceipt(receipts, 'alice', 'delivered', 300);
    expect(receipts).toEqual({ alice: { status: 'read', at: 200 } });
    // A second recipient is tracked independently.
    receipts = applyRecipientReceipt(receipts, 'bob', 'delivered', 150);
    expect(receipts).toEqual({
      alice: { status: 'read', at: 200 },
      bob: { status: 'delivered', at: 150 },
    });
  });

  it('merges per-recipient receipts from two copies, keeping the higher status each', () => {
    const existing = {
      alice: { status: 'read' as const, at: 10 },
      bob: { status: 'delivered' as const, at: 20 },
    };
    const incoming = {
      alice: { status: 'delivered' as const, at: 999 },
      carol: { status: 'read' as const, at: 5 },
    };
    expect(mergeReceipts(existing, incoming)).toEqual({
      alice: { status: 'read', at: 10 },
      bob: { status: 'delivered', at: 20 },
      carol: { status: 'read', at: 5 },
    });
    expect(mergeReceipts(undefined, undefined)).toBeUndefined();
    expect(mergeReceipts(existing, undefined)).toBe(existing);
  });

  it('applies edits and deletions', () => {
    const m = makeMessage({ body: 'old', quote: { authorId: 'x', sentAt: 1, text: 'q' } });
    const edited = applyEdit(m, { body: 'new', ranges: [], editedAt: 5 });
    expect(edited).toMatchObject({ body: 'new', edits: 1, editedAt: 5 });
    const deleted = applyDelete(edited);
    expect(deleted).toMatchObject({ deleted: true, body: '' });
    expect(deleted.quote).toBeUndefined();
    expect(applyEdit(deleted, { body: 'zombie', ranges: [], editedAt: 6 }).body).toBe('');
  });

  it('a remote delete drops the ids of the files nothing shows, and an edit keeps them', () => {
    const m = makeMessage({ body: 'old', unshownAttachmentIds: ['thumb.png'] });
    expect(applyEdit(m, { body: 'new', ranges: [], editedAt: 5 }).unshownAttachmentIds).toEqual([
      'thumb.png',
    ]);
    expect(applyDelete(m).unshownAttachmentIds).toBeUndefined();
  });

  it('replaces the preview wholesale on edit, dropping it when the edit carries none', () => {
    const m = makeMessage({ body: 'old', previews: [{ url: 'https://a.example' }] });
    const edited = applyEdit(m, {
      body: 'new https://b.example',
      ranges: [],
      editedAt: 5,
      previews: [{ url: 'https://b.example', title: 'B' }],
    });
    expect(edited.previews).toEqual([{ url: 'https://b.example', title: 'B' }]);
    const withoutPreview = applyEdit(edited, { body: 'plain text', ranges: [], editedAt: 6 });
    expect(withoutPreview.previews).toBeUndefined();
  });

  it('ignores edits older than the one shown (out-of-order delivery)', () => {
    const m = makeMessage({ body: 'v0' });
    const v2 = applyEdit(m, { body: 'v2', ranges: [], editedAt: 3000 });
    const stale = applyEdit(v2, { body: 'v1', ranges: [], editedAt: 2000 });
    expect(stale).toMatchObject({ body: 'v2', edits: 1 });
  });

  it('records who deleted a message when it was an admin', () => {
    const m = makeMessage({ authorId: 'a', pinned: true });
    expect(applyDelete(m, 'admin').deletedBy).toBe('admin');
    expect(applyDelete(m, 'a').deletedBy).toBeUndefined();
    expect(applyDelete(m).pinned).toBeUndefined();
  });

  it('a remote delete leaves no link preview, custom emoji or failed-recipient residue', () => {
    const m = makeMessage({
      authorId: 'a',
      previews: [{ url: 'https://example.com', title: 'Example' }],
      customEmoji: [
        { name: 'wave', attachment: { id: 'e1', contentType: 'image/png', url: 'blob:e' } },
      ],
      failedRecipients: ['x'],
    });
    const deleted = applyDelete(m);
    expect(deleted.previews).toBeUndefined();
    expect(deleted.customEmoji).toBeUndefined();
    expect(deleted.failedRecipients).toBeUndefined();
  });

  it('merges duplicates without losing later events', () => {
    const stored = makeMessage({
      body: 'edited',
      edits: 1,
      editedAt: 50,
      status: 'read',
      seq: 7,
      reactions: [r('👍', 'b')],
      receipts: { alice: { status: 'read', at: 10 } },
    });
    const redelivered = makeMessage({
      body: 'original',
      status: 'delivered',
      seq: 99,
      receipts: { alice: { status: 'delivered', at: 999 }, bob: { status: 'delivered', at: 5 } },
    });
    expect(mergeDuplicate(stored, redelivered)).toMatchObject({
      body: 'edited',
      status: 'read',
      seq: 7,
      reactions: [r('👍', 'b')],
      // Alice's earlier "read" isn't downgraded by the redelivery's "delivered";
      // Bob's receipt (only on the redelivered copy) still comes through.
      receipts: { alice: { status: 'read', at: 10 }, bob: { status: 'delivered', at: 5 } },
    });
    const newer = makeMessage({ body: 'newer', editedAt: 60, edits: 2 });
    expect(mergeDuplicate(stored, newer)).toMatchObject({ body: 'newer', edits: 2, seq: 7 });
  });

  it('a countdown that already runs is not "after reading" any more', () => {
    const started = makeMessage({ expiresAt: 5_000 });
    const redelivered = makeMessage({ expiresAfterReadMs: 3_600_000 });
    const merged = mergeDuplicate(started, redelivered);
    expect(merged.expiresAt).toBe(5_000);
    expect(merged).not.toHaveProperty('expiresAfterReadMs');
    // Not started yet: the duration is kept for when it is.
    expect(mergeDuplicate(makeMessage(), redelivered).expiresAfterReadMs).toBe(3_600_000);
  });

  it('brings no content back when a message deleted for everyone is delivered again', () => {
    const sent = makeMessage({
      body: 'secret',
      quote: { authorId: 'aci-2', sentAt: 1, text: 'quoted' },
      previews: [{ url: 'https://example.org', title: 'Example' }],
      sticker: { packId: 'ab', stickerId: 1 },
      unshownAttachmentIds: ['thumb'],
      failedRecipients: ['aci-3'],
    });
    const deleted = { ...applyDelete(sent, 'admin'), seq: 7 };
    expect(mergeDuplicate(deleted, sent)).toEqual(deleted);
  });

  it('(regression) commitOutgoing merge keeps our seq, nonce and attachment preview over a sync echo', () => {
    // A sync-transcript echo of our own send landed first and created the row
    // under the final (author:sentAt) id, with its own independently
    // allocated seq and no nonce (backend events never carry one) or local
    // preview url.
    const echo = makeMessage({
      authorId: 'me',
      sentAt: 100,
      seq: 42,
      status: 'read',
      reactions: [r('👍', 'friend')],
      attachments: [{ id: 'att-1', contentType: 'image/png' }],
    });
    // Our own send's result: the seq reserved when it was optimistically
    // shown, its nonce, and the attachment's local preview url.
    const final = makeMessage({
      authorId: 'me',
      sentAt: 100,
      seq: 7,
      status: 'sent',
      nonce: 'nonce-1',
      attachments: [{ id: 'att-1', contentType: 'image/png', url: 'blob:preview' }],
    });
    expect(mergeOutgoingCommit(echo, final)).toMatchObject({
      seq: 7,
      nonce: 'nonce-1',
      attachments: [{ id: 'att-1', contentType: 'image/png', url: 'blob:preview' }],
      // Still keeps what a duplicate delivery should: the max status and
      // whatever already landed on the stored row (reactions, here).
      status: 'read',
      reactions: [r('👍', 'friend')],
    });
  });

  it('(regression) commitOutgoing merge keeps our preview over a sync echo with none', () => {
    const echo = makeMessage({ authorId: 'me', sentAt: 101, seq: 43 });
    const final = makeMessage({
      authorId: 'me',
      sentAt: 101,
      seq: 8,
      previews: [{ url: 'https://example.com', title: 'Example' }],
    });
    expect(mergeOutgoingCommit(echo, final).previews).toEqual([
      { url: 'https://example.com', title: 'Example' },
    ]);
  });

  it('commitOutgoing merge does not restore content onto a message already deleted', () => {
    const echo = applyDelete(makeMessage({ authorId: 'me', sentAt: 102, seq: 44 }));
    const final = makeMessage({
      authorId: 'me',
      sentAt: 102,
      seq: 9,
      nonce: 'nonce-2',
      attachments: [{ id: 'att-2', contentType: 'image/png', url: 'blob:preview' }],
      previews: [{ url: 'https://example.com', title: 'Example' }],
      failedRecipients: ['x'],
    });
    const merged = mergeOutgoingCommit(echo, final);
    expect(merged).toMatchObject({ deleted: true, body: '', attachments: [], seq: 9 });
    expect(merged.previews).toBeUndefined();
    expect(merged.failedRecipients).toBeUndefined();
  });

  it('summarises reactions by emoji', () => {
    expect(
      summarizeReactions([r('👍', 'a', 2), r('🎯', 'b', 1), r('👍', 'c', 3)]).map((s) => [
        s.emoji,
        s.authorIds,
      ]),
    ).toEqual([
      ['🎯', ['b']],
      ['👍', ['a', 'c']],
    ]);
  });
});
