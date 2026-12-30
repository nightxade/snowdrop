import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { EndWatch, noteScrollCalls, RING_SIZE, type EndState } from './endWatch';

let lines: string[];
let state: EndState;
let watch: EndWatch;

const AT_END = { top: 1400, height: 2000, client: 600 };
const SHORT = { top: 1300, height: 2000, client: 600 };

/** The list moved (or grew) to `geometry`: what the next measure reads. */
function at(geometry: typeof AT_END): typeof AT_END {
  Object.assign(state, geometry);
  return geometry;
}

const scroll = (geometry: typeof AT_END) => {
  watch.scrolled(at(geometry));
};

const wait = (ms: number) => vi.advanceTimersByTime(ms);

/** The events of the one record written. */
const events = () =>
  lines[0]!
    .split(' events ')[1]!
    .split(';')
    .map((e) => e.split(','));
const kinds = () => events().map((e) => e[1]);

beforeEach(() => {
  vi.useFakeTimers();
  lines = [];
  state = {
    ...AT_END,
    stuck: true,
    following: false,
    heldAway: false,
    present: true,
    rows: 40,
    atBottom: true,
    zoom: 1,
    dpr: 2,
  };
  watch = new EndWatch(
    () => state,
    (line) => lines.push(line),
  );
  watch.reset(true);
  watch.fresh('arrival');
  scroll(AT_END);
  wait(1000);
});

afterEach(() => {
  watch.dispose();
  vi.useRealTimers();
});

describe('EndWatch reports a list left short of the end it holds', () => {
  it('once, 400 ms after a scroll nobody asked for, saying why', () => {
    scroll(SHORT);
    wait(399);
    expect(lines).toHaveLength(0);
    wait(1);
    expect(lines).toHaveLength(1);
    expect(lines[0]).toMatch(/^list-end-short short=100 sinceArrival=1400 sinceAway=-1 /);
    expect(lines[0]).toContain(
      ' cause=unasked-scroll stuck=1 following=0 heldAway=0 present=1 rows=40 atBottom=1 zoom=1 dpr=2 ',
    );
    expect(events().at(-1)).toEqual(['1000', 'unasked-scroll', '1300', '2000', '600']);
    wait(5000);
    expect(lines).toHaveLength(1);
  });

  it('after a height change with no scroll event', () => {
    at({ top: 1400, height: 2060, client: 600 });
    watch.changed('log-resize');
    wait(400);
    expect(lines[0]).toContain('short=60 ');
    expect(lines[0]).toContain('cause=log-resize');
  });

  it('naming what first left it short, not a re-layout after it', () => {
    scroll(SHORT);
    wait(20);
    watch.changed('log-resize');
    wait(400);
    expect(lines[0]).toContain('cause=unasked-scroll ');
  });

  it('counting from the last change, not the first', () => {
    scroll(SHORT);
    wait(300);
    watch.changed('total-height');
    wait(300);
    expect(lines).toHaveLength(0);
    wait(100);
    expect(lines).toHaveLength(1);
  });

  it('after a follow, a send, a jump to the present or an opening at the end', () => {
    for (const kind of ['follow', 'repin', 'send-follow', 'jump-present']) {
      lines.length = 0;
      wait(20_000);
      watch.input('wheel');
      wait(1000);
      watch.sent(kind);
      scroll(SHORT);
      wait(400);
      expect(lines, kind).toHaveLength(1);
      expect(kinds()).toContain(kind);
    }
  });

  it('when a reader input left the list at its end and something else moved it later', () => {
    watch.input('keydown');
    wait(1000);
    scroll(SHORT);
    wait(400);
    expect(lines).toHaveLength(1);
  });

  it('at most one record per 10 s', () => {
    scroll(SHORT);
    wait(400);
    scroll(AT_END);
    wait(1000);
    scroll(SHORT);
    wait(1000);
    expect(lines).toHaveLength(1);
    wait(8000);
    scroll(SHORT);
    wait(400);
    expect(lines).toHaveLength(2);
  });

  it('with the time since the window was last hidden or unfocused', () => {
    watch.away('blur');
    wait(200);
    watch.note('focus');
    scroll(SHORT);
    wait(400);
    expect(lines[0]).toContain('sinceAway=600 ');
  });
});

describe('EndWatch says nothing', () => {
  const none = () => {
    wait(3000);
    expect(lines).toEqual([]);
  };

  it('for a list at its end, or within 1 px of it', () => {
    scroll({ top: 1399, height: 2000, client: 600 });
    none();
  });

  it('when the list reaches the end again in time', () => {
    scroll(SHORT);
    wait(200);
    scroll(AT_END);
    none();
  });

  it('for a reader who wheels up, however far, kinetic scrolling included', () => {
    for (const top of [1340, 1399, 700]) {
      scroll(AT_END);
      wait(1000);
      watch.input('wheel');
      scroll({ ...AT_END, top: top + 0.5 });
      for (let i = 1; i <= 6; i += 1) {
        wait(200);
        scroll({ ...AT_END, top: top - i });
      }
      none();
    }
  });

  it('for a kinetic scroll that starts within a pixel of the end', () => {
    watch.input('wheel');
    scroll({ ...AT_END, top: 1399.5 });
    wait(100);
    scroll(SHORT);
    none();
  });

  it('for a deliberate move (a jump, navigation, focus), though it starts at the end', () => {
    watch.moved('jump-target');
    scroll({ ...AT_END, top: 1399.5 });
    wait(100);
    scroll(SHORT);
    none();
  });

  it('while a pointer button is down, nor after a press the list scrolled up during', () => {
    watch.press();
    scroll(SHORT);
    none();
    watch.release();
    none();
  });

  it('for a list that was never holding: opened at the divider, or resting within the slack', () => {
    watch.reset(false);
    at(SHORT);
    state.heldAway = true;
    watch.changed('total-height');
    none();
    state.heldAway = false;
    watch.input('wheel');
    scroll(SHORT);
    none();
    watch.changed('total-height');
    none();
  });

  it('for a window detached from the present', () => {
    state.present = false;
    scroll(SHORT);
    none();
  });

  it('after it is disposed', () => {
    scroll(SHORT);
    watch.dispose();
    none();
  });
});

describe('EndWatch ring', () => {
  it('says that a scroll was asked for by script, which still scrolls, until it is let go', () => {
    const el = document.createElement('div');
    const asked: unknown[] = [];
    el.scrollTo = (...args: unknown[]) => void asked.push(args);
    el.scrollBy = (...args: unknown[]) => void asked.push(args);
    const release = noteScrollCalls(el, watch);
    el.scrollTo({ top: 5 });
    el.scrollBy({ top: 6 });
    expect(asked).toEqual([[{ top: 5 }], [{ top: 6 }]]);
    scroll(SHORT);
    wait(400);
    expect(kinds().slice(-3)).toEqual(['call-scrollTo', 'call-scrollBy', 'unasked-scroll']);
    release();
    el.scrollBy({ top: 7 });
    expect(asked).toHaveLength(3);
  });

  it('keeps the last events only', () => {
    for (let i = 0; i < RING_SIZE + 10; i += 1) watch.note('focus');
    scroll(SHORT);
    wait(400);
    expect(events()).toHaveLength(RING_SIZE);
    expect(kinds().at(-1)).toBe('unasked-scroll');
  });

  it('says once that rows were drawn again, until something else happens', () => {
    watch.redrawn();
    watch.redrawn();
    scroll(SHORT);
    watch.redrawn();
    wait(400);
    expect(kinds().slice(-3)).toEqual(['rows-changed', 'unasked-scroll', 'rows-changed']);
  });

  it('starts over at an arrival or send, keeping what happened in the same moment', () => {
    watch.note('focus');
    wait(500);
    watch.sent('follow');
    watch.fresh('own-send');
    scroll(SHORT);
    wait(400);
    expect(kinds()).toEqual(['follow', 'own-send', 'scroll']);
    expect(events()[1]![0]).toBe('0');
  });

  it("labels scroll events: ours, the reader's, a press's, and unasked", () => {
    watch.own('re-check');
    scroll(AT_END);
    watch.input('wheel');
    scroll(AT_END);
    wait(1000);
    watch.press();
    scroll(AT_END);
    watch.release();
    wait(1000);
    watch.sent('repin');
    scroll(AT_END);
    wait(1000);
    scroll(SHORT);
    wait(400);
    expect(kinds()).toEqual([
      'arrival',
      'scroll',
      're-check',
      'scroll',
      'wheel',
      'reader-scroll',
      'press',
      'press-scroll',
      'release',
      'repin',
      'scroll',
      'unasked-scroll',
    ]);
  });

  it('stays inside one log line, in shapes the log redaction leaves alone', () => {
    for (let i = 0; i < RING_SIZE; i += 1)
      watch.scrolled({ top: 123456.5, height: 234567, client: 1234 });
    at(SHORT);
    watch.sent('jump-present');
    wait(400);
    expect(lines[0]!.length).toBeLessThan(1900);
    expect(lines[0]).not.toMatch(/[A-Za-z0-9+/=_-]{32}|\d{10}/);
  });
});
