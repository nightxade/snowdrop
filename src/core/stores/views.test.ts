import { describe, expect, it } from 'vitest';
import type { ConversationId } from '@/core/domain';
import {
  attentionOf,
  needsAttention,
  nextMuteEnd,
  totalUnread,
  unreadConversationIds,
} from './views';
import type { LocalState } from './local';

const id = (key: string) => key as ConversationId;
const NOW = 1_000;

describe('attentionOf', () => {
  it('counts unread for a normal chat', () => {
    expect(attentionOf({ count: 3, mentions: 1 }, false, false)).toEqual({
      count: 3,
      mentions: 1,
      hasUnread: true,
    });
  });

  it('gives a muted chat no count and no dot, but keeps its mentions', () => {
    const muted = attentionOf({ count: 3, mentions: 2 }, true, true);
    expect(muted).toEqual({ count: 0, mentions: 2, hasUnread: false });
    expect(needsAttention(muted)).toBe(true);
    expect(needsAttention(attentionOf({ count: 3, mentions: 0 }, true, false))).toBe(false);
  });

  it('counts a chat marked unread as one, unless a mention already says so', () => {
    expect(attentionOf(undefined, false, true)).toEqual({ count: 1, mentions: 0, hasUnread: true });
    expect(attentionOf({ count: 0, mentions: 1 }, false, true)).toEqual({
      count: 0,
      mentions: 1,
      hasUnread: false,
    });
    expect(needsAttention(attentionOf({ count: 0, mentions: 1 }, false, true))).toBe(true);
  });

  it('shows a mark the user set by hand on a muted chat, with no count', () => {
    const muted = attentionOf(undefined, true, true);
    expect(muted).toEqual({ count: 0, mentions: 0, hasUnread: true });
    expect(needsAttention(muted)).toBe(true);
    // What arrived in a muted chat still shows nothing.
    expect(attentionOf({ count: 3, mentions: 0 }, true, false).hasUnread).toBe(false);
  });

  it('is quiet for a read chat', () => {
    expect(needsAttention(attentionOf(undefined, false, false))).toBe(false);
    expect(needsAttention(attentionOf({ count: 0, mentions: 0 }, false, false))).toBe(false);
  });
});

describe('totalUnread and unreadConversationIds', () => {
  const base = { pinned: false, muted: false, archived: false };
  const local: LocalState['conversations'] = {
    [id('a')]: base,
    [id('muted')]: { ...base, muted: true },
    [id('marked')]: { ...base, markedUnread: true },
    [id('old')]: { ...base, archived: true },
  };
  const unread = {
    a: { count: 2, mentions: 0 },
    muted: { count: 5, mentions: 1 },
    old: { count: 9, mentions: 4 },
  };
  const ids = ['a', 'muted', 'marked', 'old', 'read'].map(id);

  it('adds up what the rows show: muted adds mentions only, marked adds one, archived nothing', () => {
    expect(totalUnread(unread, local, ids, NOW)).toEqual({
      count: 3,
      mentions: 1,
      hasUnread: true,
    });
  });

  it('lights the dot for a muted chat marked unread but adds no count', () => {
    const only = { [id('m')]: { ...base, muted: true, markedUnread: true } };
    expect(totalUnread({}, only, [id('m')], NOW)).toEqual({
      count: 0,
      mentions: 0,
      hasUnread: true,
    });
  });

  it('lists unread or marked chats, muted included; archived ones only when asked', () => {
    expect(unreadConversationIds(unread, local, ids)).toEqual([id('a'), id('muted'), id('marked')]);
    expect(unreadConversationIds(unread, local, ids, { includeArchived: true })).toEqual([
      id('a'),
      id('muted'),
      id('marked'),
      id('old'),
    ]);
  });
});

describe('nextMuteEnd', () => {
  const base = { pinned: false, archived: false };
  it('is the earliest timed mute still running, else null', () => {
    const local = {
      [id('a')]: { ...base, muted: { until: 9_000 } },
      [id('b')]: { ...base, muted: { until: 5_000 } },
      [id('old')]: { ...base, muted: { until: 500 } },
      [id('forever')]: { ...base, muted: true },
      [id('archived')]: { ...base, archived: true, muted: { until: 2_000 } },
    } as LocalState['conversations'];
    expect(nextMuteEnd(local, NOW)).toBe(5_000);
    expect(nextMuteEnd({}, NOW)).toBeNull();
  });
});
