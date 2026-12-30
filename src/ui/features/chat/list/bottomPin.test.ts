import { describe, expect, it } from 'vitest';
import { AT_END_PX, BottomPin, PIN_SLACK_PX, slackFor } from './bottomPin';

describe('BottomPin (stick / followOutput rules)', () => {
  it('a list opened at the bottom holds it while rows settle', () => {
    const pin = new BottomPin();
    pin.reset(true);
    expect(pin.shouldRepin()).toBe(true);
  });

  it('a list opened at the unread divider or a jump target does not', () => {
    const pin = new BottomPin(true);
    pin.reset(false);
    expect(pin.shouldRepin()).toBe(false);
  });

  it('opened at the divider with its end near: settling rows do not pin it', () => {
    const pin = new BottomPin();
    pin.setViewportHeight(648);
    pin.reset(false);
    // The virtualiser's first positioning and rows being measured, with the end 283 px away.
    pin.onReachedBottom();
    pin.onScroll(283, 1507);
    pin.onScroll(240, 1550);
    expect(pin.isHeldAway).toBe(true);
    expect(pin.shouldRepin()).toBe(false);
  });

  it('a reader released from the divider follows if the end is on screen, and not if it is below', () => {
    const shown = new BottomPin();
    shown.reset(false);
    shown.onReachedBottom();
    expect(shown.shouldRepin()).toBe(false);
    shown.onReaderInput('down');
    expect(shown.isHeldAway).toBe(false);
    expect(shown.shouldRepin()).toBe(true);

    const below = new BottomPin();
    below.setViewportHeight(648);
    below.reset(false);
    below.onReaderInput('down');
    below.onScroll(200, 1600);
    expect(below.shouldRepin()).toBe(false);
  });

  it('a list held at the divider is released by reaching the very bottom, or by a jump there', () => {
    const reached = new BottomPin();
    reached.reset(false);
    reached.onScroll(0, 2000);
    expect(reached.isHeldAway).toBe(false);
    expect(reached.shouldRepin()).toBe(true);

    const jumped = new BottomPin();
    jumped.reset(false);
    jumped.beginFollow(500);
    expect(jumped.isHeldAway).toBe(false);
    expect(jumped.shouldRepin()).toBe(true);
  });

  it('a list opened at the bottom is never held', () => {
    const pin = new BottomPin();
    pin.reset(true);
    expect(pin.isHeldAway).toBe(false);
    pin.onScroll(400, 600);
    pin.onReachedBottom();
    expect(pin.shouldRepin()).toBe(true);
  });

  it('being scrolled up past the slack survives a new message and a row resize', () => {
    const pin = new BottomPin(true);
    pin.onScroll(PIN_SLACK_PX + 1);
    // A new message arrives / an image above finishes loading:
    expect(pin.shouldRepin()).toBe(false);
    expect(pin.isStuck).toBe(false);
    // …and the content growing (no scroll event) changes nothing.
    expect(pin.shouldRepin()).toBe(false);
  });

  /** A list resting at its end, 1000 px down. */
  const atEnd = () => {
    const pin = new BottomPin();
    pin.setViewportHeight(800);
    pin.reset(true);
    pin.onScroll(0, 1000);
    pin.onReachedBottom();
    return pin;
  };

  it('a reader who scrolls up past the space under the newest message is never moved', () => {
    const at = atEnd();
    at.onReaderInput('up');
    at.onScroll(AT_END_PX, 1000 - AT_END_PX);
    expect(at.shouldRepin()).toBe(true);
    at.onLeftBottom();
    at.onScroll(AT_END_PX + 1, 1000 - AT_END_PX - 1);
    expect(at.shouldRepin()).toBe(false);
  });

  it('a reader who has left is not taken back by coming part of the way down, only by the end', () => {
    const pin = atEnd();
    pin.onReaderInput('up');
    pin.onLeftBottom();
    pin.onScroll(300, 700);
    pin.onReaderInput('down');
    pin.onScroll(60, 940);
    expect(pin.shouldRepin()).toBe(false);
    pin.onScroll(0, 1000);
    expect(pin.shouldRepin()).toBe(true);
  });

  it('a scroll up of which the first bit still leaves the end on screen goes on to release it', () => {
    const pin = atEnd();
    pin.onReaderInput('up');
    pin.onScroll(0.5, 999.5);
    pin.onScroll(8, 992);
    pin.onLeftBottom();
    pin.onScroll(40, 960);
    expect(pin.shouldRepin()).toBe(false);
  });

  it('a jump to a message a little way up is the reader leaving; one that opens the list there holds it', () => {
    const jumped = atEnd();
    jumped.onReaderMove();
    jumped.onLeftBottom();
    jumped.onScroll(90, 910);
    expect(jumped.shouldRepin()).toBe(false);

    const opened = new BottomPin();
    opened.reset(false);
    opened.onReaderMove();
    expect(opened.isHeldAway).toBe(true);
  });

  it('a list that moved with no input from the reader still holds its end', () => {
    const pin = atEnd();
    pin.onLeftBottom();
    pin.onScroll(104, 896);
    expect(pin.shouldRepin()).toBe(true);
    // Nor does a wheel turned down at the end, or one that has since come back to it, make it theirs.
    const down = atEnd();
    down.onReaderInput('down');
    down.onScroll(104, 896);
    expect(down.shouldRepin()).toBe(true);
    const back = atEnd();
    back.onReaderInput('up');
    back.onScroll(50, 950);
    back.onScroll(0, 1000);
    back.onScroll(104, 896);
    expect(back.shouldRepin()).toBe(true);
  });

  it('the slack is half the visible height, and never less than the minimum', () => {
    expect(slackFor(800)).toBe(400);
    expect(slackFor(100)).toBe(PIN_SLACK_PX);
  });

  it('moved with no input, up to half a page away it keeps following; past it, not', () => {
    const near = new BottomPin(true);
    near.setViewportHeight(800);
    near.onScroll(400);
    expect(near.shouldRepin()).toBe(true);
    const far = new BottomPin(true);
    far.setViewportHeight(800);
    far.onScroll(401);
    expect(far.shouldRepin()).toBe(false);
  });

  it('re-pins when the composer grows only if it was holding the bottom', () => {
    const stuck = new BottomPin(true);
    expect(stuck.shouldRepin()).toBe(true);
    const reading = new BottomPin(true);
    reading.onScroll(400);
    expect(reading.shouldRepin()).toBe(false);
  });

  it('sticks again once the reader returns to the bottom (or jumps there)', () => {
    const pin = new BottomPin(true);
    pin.onScroll(500);
    pin.onScroll(0);
    expect(pin.isStuck).toBe(true);
    pin.onScroll(500);
    pin.onReachedBottom();
    expect(pin.isStuck).toBe(true);
  });

  describe('following the newest message', () => {
    it('the reader scrolling up a little during a follow takes the pin away', () => {
      const pin = new BottomPin(true);
      pin.setViewportHeight(800);
      pin.beginFollow(1000);
      pin.onReaderInput('up');
      pin.onScroll(100, 990);
      expect(pin.shouldRepin()).toBe(false);
    });

    it("the list's own scrolling does not release the pin, however far the new row put the bottom", () => {
      const pin = new BottomPin(true);
      // A new message made the bottom 140px away; the smooth scroll to it fires events on the way.
      pin.beginFollow(1000);
      pin.onScroll(130, 1010);
      pin.onScroll(80, 1060);
      pin.onScroll(0, 1140);
      expect(pin.isStuck).toBe(true);
      // The next message is followed too.
      pin.beginFollow(1140);
      pin.onScroll(90, 1160);
      expect(pin.shouldRepin()).toBe(true);
    });

    it('the reader scrolling up during a follow takes the pin away', () => {
      const pin = new BottomPin(true);
      pin.beginFollow(1000);
      pin.onScroll(130, 1010);
      pin.onScroll(200, 900);
      expect(pin.isStuck).toBe(false);
      // …and the list does not follow again until they come back.
      expect(pin.shouldRepin()).toBe(false);
    });

    it('a long jump up right after a follow began still releases the pin', () => {
      const pin = new BottomPin(true);
      pin.beginFollow(1000);
      pin.onScroll(900, 100); // Home / Page Up: one event, far away
      expect(pin.isStuck).toBe(false);
    });

    it('a scroll with no position to compare keeps the old rule', () => {
      const pin = new BottomPin(true);
      pin.beginFollow();
      pin.onScroll(130, 1010);
      expect(pin.isStuck).toBe(false);
    });

    it('beginFollow holds the pin for a reader who had left, as a jump to the present does', () => {
      const pin = new BottomPin(true);
      pin.onScroll(400, 600);
      expect(pin.isStuck).toBe(false);
      pin.beginFollow(600);
      expect(pin.shouldRepin()).toBe(true);
    });

    it('outside a follow, scrolling away releases the pin even when moving down', () => {
      const pin = new BottomPin(true);
      pin.onScroll(100, 500);
      pin.onScroll(300, 600);
      expect(pin.isStuck).toBe(false);
    });
  });
});
