import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MAX_TIMER_MS, systemScheduler } from './clock';

const DAY = 86_400_000;

describe('systemScheduler', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('fires a short timer once, on time', () => {
    const fn = vi.fn();
    systemScheduler.setTimeout(fn, 1000);
    vi.advanceTimersByTime(999);
    expect(fn).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(fn).toHaveBeenCalledTimes(1);
  });

  it('never hands the engine a delay above its limit', () => {
    const spy = vi.spyOn(globalThis, 'setTimeout');
    systemScheduler.setTimeout(() => {}, 28 * DAY);
    vi.advanceTimersByTime(28 * DAY);
    const delays = spy.mock.calls.map((c) => Number(c[1]));
    expect(delays.length).toBeGreaterThan(1);
    for (const d of delays) expect(d).toBeLessThanOrEqual(MAX_TIMER_MS);
    spy.mockRestore();
  });

  it('fires a four-week timer exactly once, at the deadline, without spinning', () => {
    const spy = vi.spyOn(globalThis, 'setTimeout');
    const fn = vi.fn();
    systemScheduler.setTimeout(fn, 28 * DAY);
    vi.advanceTimersByTime(28 * DAY - 1);
    expect(fn).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(fn).toHaveBeenCalledTimes(1);
    expect(spy.mock.calls.length).toBeLessThanOrEqual(3);
    vi.advanceTimersByTime(60 * DAY);
    expect(fn).toHaveBeenCalledTimes(1);
    spy.mockRestore();
  });

  it('cancels whichever timer is current, before and after a re-arm', () => {
    const early = vi.fn();
    const cancelEarly = systemScheduler.setTimeout(early, 28 * DAY);
    cancelEarly();
    vi.advanceTimersByTime(40 * DAY);
    expect(early).not.toHaveBeenCalled();

    const late = vi.fn();
    const cancelLate = systemScheduler.setTimeout(late, 28 * DAY);
    vi.advanceTimersByTime(25 * DAY); // past the first (clamped) timer
    cancelLate();
    vi.advanceTimersByTime(10 * DAY);
    expect(late).not.toHaveBeenCalled();
  });
});
