import { describe, expect, it } from 'vitest';
import { ManualScheduler } from '@/core/lib';
import { UnreadSync } from './unreadSync';

describe('UnreadSync', () => {
  it('debounces bursts of notify() into a single compute()+send()', () => {
    const scheduler = new ManualScheduler();
    let computed = 0;
    const sent: { count: number; mentions: number }[] = [];
    const sync = new UnreadSync(
      scheduler,
      () => {
        computed += 1;
        return { count: 3, mentions: 0 };
      },
      (total) => sent.push(total),
      250,
    );

    sync.notify();
    sync.notify();
    sync.notify();
    expect(sent).toEqual([]); // nothing until the debounce fires.
    scheduler.advance(250);
    expect(computed).toBe(1);
    expect(sent).toEqual([{ count: 3, mentions: 0 }]);
  });

  it('skips the send when the computed total did not change', () => {
    const scheduler = new ManualScheduler();
    let count = 3;
    const sent: { count: number; mentions: number }[] = [];
    const sync = new UnreadSync(
      scheduler,
      () => ({ count, mentions: 0 }),
      (total) => sent.push(total),
      250,
    );

    sync.flush();
    expect(sent).toEqual([{ count: 3, mentions: 0 }]);

    // Same total again: notified, but nothing new is sent.
    sync.notify();
    scheduler.advance(250);
    expect(sent).toHaveLength(1);

    // A real change: sent again.
    count = 5;
    sync.notify();
    scheduler.advance(250);
    expect(sent).toEqual([
      { count: 3, mentions: 0 },
      { count: 5, mentions: 0 },
    ]);
  });

  it('flush() sends immediately regardless of any pending debounce', () => {
    const scheduler = new ManualScheduler();
    const sent: number[] = [];
    const sync = new UnreadSync(
      scheduler,
      () => ({ count: 1, mentions: 0 }),
      (total) => sent.push(total.count),
    );
    sync.flush();
    expect(sent).toEqual([1]);
  });

  it('dispose() cancels a pending debounce', () => {
    const scheduler = new ManualScheduler();
    const sent: number[] = [];
    const sync = new UnreadSync(
      scheduler,
      () => ({ count: 1, mentions: 0 }),
      (total) => sent.push(total.count),
      250,
    );
    sync.notify();
    sync.dispose();
    scheduler.advance(1_000);
    expect(sent).toEqual([]);
  });

  describe('a timed mute ending', () => {
    function setup(muteEnds: number | null) {
      const scheduler = new ManualScheduler();
      let now = 0;
      let ends = muteEnds;
      let count = 0;
      const sent: number[] = [];
      const sync = new UnreadSync(
        scheduler,
        () => {
          if (ends !== null && ends <= now) ends = null;
          count = ends === null ? 4 : 0;
          return { count, mentions: 0 };
        },
        (total) => sent.push(total.count),
        250,
        { now: () => now, next: () => (ends !== null && ends > now ? ends : null) },
      );
      const advance = (ms: number) => {
        now += ms;
        scheduler.advance(ms);
      };
      return { sync, sent, advance, setEnds: (at: number | null) => (ends = at) };
    }

    it('re-counts when the earliest mute ends, with no store change', () => {
      const { sync, sent, advance } = setup(60_000);
      sync.flush();
      expect(sent).toEqual([0]);
      advance(59_999);
      expect(sent).toEqual([0]);
      advance(1);
      expect(sent).toEqual([0, 4]);
    });

    it('re-arms to the new earliest end when the mutes change, and stops with none left', () => {
      const { sync, sent, advance, setEnds } = setup(60_000);
      sync.flush();
      setEnds(10_000);
      sync.notify();
      advance(250);
      advance(9_750);
      expect(sent).toEqual([0, 4]);
      advance(100_000);
      expect(sent).toEqual([0, 4]);
    });

    it('is cancelled on dispose', () => {
      const { sync, sent, advance } = setup(60_000);
      sync.flush();
      sync.dispose();
      advance(120_000);
      expect(sent).toEqual([0]);
    });
  });
});
