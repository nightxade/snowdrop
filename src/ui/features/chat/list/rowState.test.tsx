import { act, cleanup, render } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { MessageId } from '@/core/domain';
import { RowState, RowStateProvider, useRowFlashing, useRowHovered } from './rowState';

afterEach(cleanup);

const a = 'a' as MessageId;
const b = 'b' as MessageId;

describe('RowState', () => {
  it('has one hovered row: hovering another moves it, and a late leave of the old row is ignored', () => {
    const rows = new RowState();
    rows.setHovered(a);
    expect(rows.isHovered(a)).toBe(true);
    rows.setHovered(b);
    expect(rows.isHovered(a)).toBe(false);
    expect(rows.isHovered(b)).toBe(true);
    // A row scrolled out from under a still pointer sends its leave late: it must not clear b.
    rows.leave(a);
    expect(rows.isHovered(b)).toBe(true);
    rows.leave(b);
    expect(rows.isHovered(b)).toBe(false);
  });

  it('has one flashing row: a second flash moves it, never two at once', () => {
    const rows = new RowState();
    rows.flash(a);
    rows.flash(b);
    expect(rows.isFlashing(a)).toBe(false);
    expect(rows.isFlashing(b)).toBe(true);
    rows.flash(null);
    expect(rows.isFlashing(b)).toBe(false);
  });

  it('does not notify when nothing changed, and stops notifying after unsubscribe', () => {
    const rows = new RowState();
    const listener = vi.fn();
    const off = rows.subscribe(listener);
    rows.setHovered(a);
    rows.setHovered(a);
    expect(listener).toHaveBeenCalledTimes(1);
    off();
    rows.setHovered(b);
    expect(listener).toHaveBeenCalledTimes(1);
  });

  it('keeps the roving tab stop and the entered row exclusive, and knows whether the tab stop is rendered', () => {
    const rows = new RowState();
    rows.setActive(a);
    expect(rows.activeMounted).toBe(false);
    const unmount = rows.mount(a);
    expect(rows.activeMounted).toBe(true);
    rows.setActive(b);
    expect(rows.isActive(a)).toBe(false);
    expect(rows.activeId).toBe(b);
    expect(rows.activeMounted).toBe(false);
    unmount();
    rows.enter(a);
    rows.enter(b);
    expect(rows.isEntered(a)).toBe(false);
    expect(rows.isEntered(b)).toBe(true);
  });

  it('runs an action only on a mounted row, and a stale unregister leaves the new handler', () => {
    const rows = new RowState();
    expect(rows.runAction(a, 'reply')).toBe(false);
    const first = vi.fn(() => true);
    const second = vi.fn(() => true);
    const offFirst = rows.registerActions(a, first);
    rows.registerActions(a, second);
    offFirst();
    expect(rows.runAction(a, 'reply')).toBe(true);
    expect(second).toHaveBeenCalledWith('reply');
    expect(first).not.toHaveBeenCalled();
  });

  it('re-renders only the rows whose own flag flips', () => {
    const rows = new RowState();
    const renders = { a: 0, b: 0 };
    function Row({ id }: { id: MessageId }) {
      const hovered = useRowHovered(id);
      const flashing = useRowFlashing(id);
      renders[id as 'a' | 'b']++;
      return <li data-testid={id} data-hovered={hovered} data-flashing={flashing} />;
    }
    const { getByTestId } = render(
      <RowStateProvider value={rows}>
        <ul>
          <Row id={a} />
          <Row id={b} />
        </ul>
      </RowStateProvider>,
    );
    act(() => {
      rows.setHovered(a);
    });
    expect(getByTestId('a').getAttribute('data-hovered')).toBe('true');
    expect(getByTestId('b').getAttribute('data-hovered')).toBe('false');
    const before = { ...renders };
    act(() => {
      rows.setHovered(b);
    });
    // Both flags flipped (a off, b on): each row re-rendered once, none twice.
    expect(renders.a - before.a).toBe(1);
    expect(renders.b - before.b).toBe(1);
    const mid = { ...renders };
    act(() => {
      rows.flash(a);
    });
    expect(getByTestId('a').getAttribute('data-flashing')).toBe('true');
    expect(renders.b).toBe(mid.b);
  });
});
