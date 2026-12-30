/**
 * TEMPORARY DIAGNOSTIC (DECISIONS C3a): remove once it has shown what leaves the list short.
 *
 * The list "holds the end" once it landed there or was sent there, until the reader or a deliberate
 * move takes it away. Holding it and still short of it `QUIET_MS` after the last scroll or height
 * change is the reported bug: one log record says how short, and the events that led there. It only
 * watches, never scrolls. Numbers and fixed words only: no ids, names, text or message times.
 *
 * Kept free of React and the virtualiser so the rules are unit-testable.
 */

/** How long after the last scroll event or height change the list must still be short. */
const QUIET_MS = 400;
/** After reader input, a deliberate move or a reader's own scroll event: the next scrolls are theirs. */
const READER_MS = 300;
/** A jump or a navigation can take longer than a wheel to start scrolling. */
const MOVE_MS = 500;
/** How long after one of the list's own scrolls (and after each event of it) a scroll event is its own. */
const OWN_START_MS = 500;
const OWN_GAP_MS = 150;
/** Events this close before an arrival or send belong to it (the follow is decided before it is noticed). */
const SAME_MOMENT_MS = 100;
const RECORD_EVERY_MS = 10_000;
export const RING_SIZE = 30;

export interface Geometry {
  top: number;
  height: number;
  client: number;
}

export interface EndState extends Geometry {
  stuck: boolean;
  following: boolean;
  heldAway: boolean;
  present: boolean;
  rows: number;
  atBottom: boolean;
  zoom: number;
  dpr: number;
}

interface Entry extends Geometry {
  at: number;
  kind: string;
}

const short = (g: Geometry) => g.height - g.top - g.client;
const tenth = (n: number) => Math.round(n * 10) / 10;

export class EndWatch {
  private ring: Entry[] = [];
  private holding = false;
  private pressed = false;
  private movedUpInPress = false;
  private readerUntil = 0;
  private ownUntil = 0;
  private lastTop = 0;
  private changedAt = 0;
  private cause = 'none';
  private arrivedAt: number | null = null;
  private awayAt: number | null = null;
  private recordedAt = Number.NEGATIVE_INFINITY;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    private readonly state: () => EndState | null,
    private readonly write: (line: string) => void,
    private readonly now: () => number = () => Date.now(),
  ) {}

  /** A (re)mounted list, opened at its end or held elsewhere. */
  reset(atEnd: boolean): void {
    this.ring = [];
    this.holding = atEnd;
    this.readerUntil = 0;
    this.arrivedAt = null;
    this.cause = 'none';
    if (!atEnd) return;
    this.ownUntil = this.now() + OWN_START_MS;
    this.arm();
  }

  /** A message arrived or the user sent one: the record starts from here. */
  fresh(kind: string): void {
    const now = this.now();
    this.ring = this.ring.filter((e) => now - e.at <= SAME_MOMENT_MS);
    this.arrivedAt = now;
    this.add(kind);
  }

  /** The list was sent to the end (a send, a followed arrival, a jump to present): it holds it. */
  sent(kind: string): void {
    this.holding = true;
    this.readerUntil = 0;
    this.own(kind);
    this.arm();
  }

  /** One of the list's own scrolls is about to happen. */
  own(kind: string): void {
    this.ownUntil = this.now() + OWN_START_MS;
    this.add(kind);
  }

  /** A deliberate move away (a jump, navigation, focus on a row off screen): not held any more. */
  moved(kind: string): void {
    this.holding = false;
    this.readerUntil = this.now() + MOVE_MS;
    this.add(kind);
  }

  /** The reader's own input to the list. */
  input(kind: string): void {
    this.holding = false;
    this.readerUntil = this.now() + READER_MS;
    this.add(kind);
    this.arm();
  }

  note(kind: string): void {
    this.add(kind);
  }

  /** Something in the rows was drawn anew: said once for a run of them, so that the ring keeps the rest. */
  redrawn(): void {
    if (this.ring.at(-1)?.kind !== 'rows-changed') this.add('rows-changed');
  }

  /** The window was hidden or lost focus. */
  away(kind: string): void {
    this.awayAt = this.now();
    this.add(kind);
  }

  /** Something changed height: the rows' total, the viewport, or the rendered list itself. */
  changed(kind: string): void {
    this.add(kind);
    this.arm();
  }

  press(): void {
    this.pressed = true;
    this.movedUpInPress = false;
    this.add('press');
  }

  release(): void {
    if (!this.pressed) return;
    this.pressed = false;
    this.add('release');
    if (this.movedUpInPress) {
      const state = this.state();
      if (state && short(state) > 1) this.holding = false;
    }
    this.arm();
  }

  scrolled(geometry: Geometry): void {
    const now = this.now();
    let kind = 'unasked-scroll';
    if (this.pressed) {
      kind = 'press-scroll';
      if (geometry.top < this.lastTop) this.movedUpInPress = true;
    } else if (now < this.readerUntil) {
      kind = 'reader-scroll';
      this.readerUntil = Math.max(this.readerUntil, now + READER_MS);
      this.holding = false;
    } else if (now < this.ownUntil) {
      kind = 'scroll';
      this.ownUntil = Math.max(this.ownUntil, now + OWN_GAP_MS);
    }
    if (short(geometry) <= 1) this.holding = true;
    this.lastTop = geometry.top;
    this.add(kind, geometry);
    this.arm();
  }

  dispose(): void {
    clearTimeout(this.timer);
    this.timer = undefined;
  }

  private add(kind: string, geometry: Geometry | null = this.state()): void {
    const { top, height, client } = geometry ?? { top: 0, height: 0, client: 0 };
    // The cause: the first event that saw the list short since it was last at its end.
    if (geometry && short(geometry) <= 1) this.cause = 'none';
    else if (geometry && this.cause === 'none') this.cause = kind;
    this.ring.push({ at: this.now(), kind, top, height, client });
    if (this.ring.length > RING_SIZE) this.ring.shift();
  }

  /** One timer, pushed back by looking at `changedAt` when it fires rather than restarted. */
  private arm(): void {
    this.changedAt = this.now();
    this.wake(QUIET_MS);
  }

  private wake(ms: number): void {
    this.timer ??= setTimeout(() => {
      this.timer = undefined;
      this.check();
    }, ms);
  }

  private check(): void {
    // A pressed pointer: its release looks again.
    if (this.pressed) return;
    const now = this.now();
    const wait = Math.max(this.changedAt + QUIET_MS, this.readerUntil) - now;
    if (wait > 0) {
      this.wake(wait);
      return;
    }
    const state = this.state();
    if (!state) return;
    const distance = short(state);
    if (distance <= 1) {
      // Left alone at its end (a key or a wheel down that moved nothing): held again.
      if (!state.heldAway) this.holding = true;
      return;
    }
    if (!this.holding || !state.present || now - this.recordedAt < RECORD_EVERY_MS) return;
    this.recordedAt = now;
    this.write(this.line(state, distance, now));
  }

  private line(state: EndState, distance: number, now: number): string {
    const since = (at: number | null) => (at === null ? -1 : Math.round(now - at));
    const origin = this.arrivedAt ?? this.ring[0]?.at ?? now;
    const events = this.ring
      .map((e) =>
        [Math.round(e.at - origin), e.kind, tenth(e.top), tenth(e.height), tenth(e.client)].join(),
      )
      .join(';');
    const flag = (on: boolean) => (on ? 1 : 0);
    return [
      'list-end-short',
      `short=${tenth(distance)}`,
      `sinceArrival=${since(this.arrivedAt)}`,
      `sinceAway=${since(this.awayAt)}`,
      `cause=${this.cause}`,
      `stuck=${flag(state.stuck)}`,
      `following=${flag(state.following)}`,
      `heldAway=${flag(state.heldAway)}`,
      `present=${flag(state.present)}`,
      `rows=${state.rows}`,
      `atBottom=${flag(state.atBottom)}`,
      `zoom=${state.zoom}`,
      `dpr=${tenth(state.dpr)}`,
      'events',
      events,
    ].join(' ');
  }
}

/**
 * Notes every scroll of `el` that a script asks for, the virtualiser's own among them: a scroll with no
 * such note before it is the web engine's. Returns what ends it.
 */
export function noteScrollCalls(el: HTMLElement, watch: EndWatch): () => void {
  const scrollTo = el.scrollTo.bind(el) as (...args: unknown[]) => void;
  const scrollBy = el.scrollBy.bind(el) as (...args: unknown[]) => void;
  el.scrollTo = (...args: unknown[]) => {
    watch.note('call-scrollTo');
    scrollTo(...args);
  };
  el.scrollBy = (...args: unknown[]) => {
    watch.note('call-scrollBy');
    scrollBy(...args);
  };
  return () => {
    el.scrollTo = scrollTo;
    el.scrollBy = scrollBy;
  };
}
