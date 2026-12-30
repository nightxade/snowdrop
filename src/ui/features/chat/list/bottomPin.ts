/**
 * Whether the message list should hold its bottom edge in place.
 *
 * "Stuck" means the user is reading the newest messages: then rows growing
 * (images, fonts, a reaction), the viewport shrinking (the composer grows,
 * a reply bar opens) or a new message must keep the bottom in view. The
 * moment the user moves any of the newest message out of sight it un-sticks,
 * and nothing may pull them back down until they return to the bottom
 * themselves (or jump there, or send).
 *
 * Kept free of React and the virtualiser so the rules are unit-testable.
 */
/**
 * How far from the bottom still counts as "at the bottom": the space under the newest message, so all
 * of it is on screen. Also the virtualiser's at-bottom threshold: it scrolls to the end by itself when
 * a list within it grows or its viewport shrinks.
 */
export const AT_END_PX = 20;

/**
 * How far a list that moved with no input from the reader may end up from the bottom and still hold it:
 * half its visible height, and never less than this. Further away something took it there on purpose.
 */
export const PIN_SLACK_PX = 120;

/** The slack for a list whose visible height is `viewportHeight` px (see `PIN_SLACK_PX`). */
export function slackFor(viewportHeight: number): number {
  return Math.max(PIN_SLACK_PX, Math.round(viewportHeight / 2));
}

export class BottomPin {
  private stuck: boolean;
  /**
   * The list is scrolling itself to the newest message (a smooth follow, a
   * re-pin, a jump): its own scroll events are far from the bottom until it
   * lands, and must not read as the user leaving.
   */
  private following = false;
  /** Where the previous scroll event left `scrollTop`, to tell moving down from moving up. */
  private lastTop: number | null = null;
  /** The reader is moving the list, and not down: scrolling up is theirs until it is back at the end. */
  private readerUp = false;
  private slack = PIN_SLACK_PX;
  /**
   * Opened at the unread divider or a jump target. Until the reader moves the list themselves, reaches
   * the very bottom or jumps there, the virtualiser saying "at the bottom" (its first positioning, rows
   * settling, an end that happens to be on screen) neither pins the list nor counts as the reader
   * being there.
   */
  private heldAway = false;
  /** What the virtualiser last said about being at the bottom (within `AT_END_PX`). */
  private reportedBottom = false;

  constructor(initiallyStuck = false) {
    this.stuck = initiallyStuck;
  }

  get isStuck(): boolean {
    return this.stuck;
  }

  /** Whether the list is still held where it was opened (see `heldAway`). */
  get isHeldAway(): boolean {
    return this.heldAway;
  }

  /** Whether the list is scrolling itself to the newest message (see `following`). */
  get isFollowing(): boolean {
    return this.following;
  }

  /** The list's visible height changed: the slack is half of it. */
  setViewportHeight(height: number): void {
    this.slack = slackFor(height);
  }

  /** A (re)mounted list starting at the bottom starts stuck; one opened at a divider or jump target doesn't. */
  reset(stuck: boolean): void {
    this.stuck = stuck;
    this.following = false;
    this.lastTop = null;
    this.readerUp = false;
    this.heldAway = !stuck;
    this.reportedBottom = false;
  }

  /**
   * Every scroll, user or programmatic: distance from the bottom edge in px,
   * and `scrollTop` when known. The reader moving up takes the pin away as
   * soon as the end is out of sight. A scroll nobody asked for takes it only
   * beyond the slack, and not at all while the list is following the newest
   * message and moving down: that is its own animation.
   */
  onScroll(distanceFromBottom: number, scrollTop?: number): void {
    const movedUp = scrollTop !== undefined && (this.lastTop === null || scrollTop < this.lastTop);
    if (scrollTop !== undefined) this.lastTop = scrollTop;
    if (distanceFromBottom <= 1) {
      this.stuck = true;
      this.following = false;
      this.heldAway = false;
      if (!movedUp) this.readerUp = false;
    } else if (distanceFromBottom <= AT_END_PX) {
      // On screen: neither leaves the end nor, for a list held where it opened, reaches it.
      if (!this.heldAway) this.stuck = true;
    } else if (
      (this.readerUp && movedUp) ||
      (distanceFromBottom > this.slack && (!this.following || movedUp))
    ) {
      this.stuck = false;
      this.following = false;
    }
  }

  /** The virtualiser reached the bottom (e.g. after a jump to present). */
  onReachedBottom(): void {
    this.reportedBottom = true;
    if (this.heldAway) return;
    this.stuck = true;
    this.following = false;
  }

  /** The virtualiser is no longer at the bottom. */
  onLeftBottom(): void {
    this.reportedBottom = false;
  }

  /**
   * The reader moves the list themselves (wheel, touch, a key, the scroll bar). Up is also what may
   * turn out to be either.
   */
  onReaderInput(direction: 'up' | 'down'): void {
    this.readerUp = direction === 'up';
    if (!this.heldAway) return;
    this.heldAway = false;
    // Released with the end on screen: as if they had scrolled there.
    this.stuck = this.reportedBottom;
  }

  /** The list is about to be moved for the reader: a jump to a message, a command. */
  onReaderMove(): void {
    this.readerUp = true;
  }

  /**
   * The list is about to scroll itself to the bottom (see `following`); it also holds the pin.
   * `scrollTop` is where it stands now, so the first scroll of the follow can be told from the reader moving up.
   */
  beginFollow(scrollTop?: number): void {
    this.stuck = true;
    this.following = true;
    this.heldAway = false;
    if (scrollTop !== undefined) this.lastTop = scrollTop;
  }

  /**
   * Content height or viewport height changed (rows measured, composer
   * resized, message appended). Returns whether to scroll back to the bottom.
   */
  shouldRepin(): boolean {
    return this.stuck;
  }
}
