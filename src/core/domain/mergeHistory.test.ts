/** What a copy from a newer history archive adds to a stored message (after linking again). */
import { describe, expect, it } from 'vitest';
import { mergeDuplicate, reactTo } from './messageOps';
import { makeMessage } from './testing';

const stored = makeMessage({
  historyCursor: 'archive-1:1',
  reactions: [{ authorId: 'ada', emoji: 'a', at: 10 }],
});
const archived = (reactions: { authorId: string; emoji: string; at: number }[]) =>
  makeMessage({ ...stored, historyCursor: 'archive-2:1', reactions });

describe('reactions from a newer archive', () => {
  it('adds what was reacted while unlinked, and takes a newer change of one stored', () => {
    const merged = mergeDuplicate(
      stored,
      archived([
        { authorId: 'ada', emoji: 'b', at: 20 },
        { authorId: 'bob', emoji: 'c', at: 15 },
      ]),
    );
    expect(merged.reactions.map((r) => r.emoji).sort()).toEqual(['b', 'c']);
  });

  it('keeps the stored one where it is newer', () => {
    const merged = mergeDuplicate(stored, archived([{ authorId: 'ada', emoji: 'old', at: 5 }]));
    expect(merged.reactions).toEqual(stored.reactions);
  });

  it('does not bring back a reaction removed since', () => {
    const removed = reactTo(stored, { authorId: 'ada', emoji: 'a', at: 30 }, true);
    expect(removed.reactions).toEqual([]);
    const merged = mergeDuplicate(removed, archived([{ authorId: 'ada', emoji: 'a', at: 10 }]));
    expect(merged.reactions).toEqual([]);
  });

  it('takes nothing from the same archive walked again', () => {
    const again = makeMessage({ ...stored, reactions: [{ authorId: 'bob', emoji: 'c', at: 15 }] });
    expect(mergeDuplicate(stored, again).reactions).toEqual(stored.reactions);
  });
});
