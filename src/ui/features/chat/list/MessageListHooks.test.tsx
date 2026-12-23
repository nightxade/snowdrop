import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { messageId, type MessageId, type RenderItem } from '@/core/domain';
import { RowState } from './rowState';
import { useJumpTarget } from './useJumpTarget';
import { useUnreadDivider } from './useUnreadDivider';

const idA = messageId('alice', 1);
const idB = messageId('alice', 2);

function messageItem(id: MessageId): RenderItem {
  return { type: 'message', id, key: id, continuation: false } as unknown as RenderItem;
}

beforeEach(() => {
  vi.useFakeTimers({
    toFake: ['setTimeout', 'clearTimeout', 'requestAnimationFrame', 'cancelAnimationFrame'],
  });
});
afterEach(() => {
  vi.useRealTimers();
});

describe('useJumpTarget', () => {
  function setup(rows = new RowState()) {
    const items = [messageItem(idA), messageItem(idB)];
    const virtuoso = { current: { scrollToIndex: vi.fn() } };
    const scroller = { current: document.createElement('div') };
    const hook = renderHook(() =>
      useJumpTarget({
        items,
        virtuoso: virtuoso as never,
        scroller,
        rows,
        reducedMotion: () => true,
      }),
    );
    return { hook, rows, virtuoso };
  }

  /**
   * A jump to `idA` whose row the virtualiser has not drawn yet. As in a browser, `focus()` on a
   * `visibility: hidden` element does nothing (happy-dom would focus it).
   */
  function jumpToHiddenRow() {
    const scroller = document.createElement('div');
    const row = document.createElement('div');
    row.tabIndex = -1;
    row.dataset.messageId = idA;
    row.style.visibility = 'hidden';
    const focus = row.focus.bind(row);
    row.focus = () => {
      if (row.style.visibility !== 'hidden') focus();
    };
    const elsewhere = document.createElement('button');
    scroller.append(row);
    document.body.append(scroller, elsewhere);
    const items = [messageItem(idA)];
    const virtuoso = { current: { scrollToIndex: vi.fn() } };
    const hook = renderHook(() =>
      useJumpTarget({
        items,
        virtuoso: virtuoso as never,
        scroller: { current: scroller },
        rows: new RowState(),
        reducedMotion: () => true,
      }),
    );
    act(() => {
      hook.result.current.setTarget({ id: idA, flash: false, focus: true });
    });
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    const show = () => {
      row.style.visibility = '';
      act(() => {
        vi.advanceTimersByTime(500);
      });
    };
    const remove = () => {
      hook.unmount();
      scroller.remove();
      elsewhere.remove();
    };
    return { row, elsewhere, show, remove };
  }

  it('focuses a target that the list draws late, once it is drawn', () => {
    const { row, show, remove } = jumpToHiddenRow();
    show();
    expect(document.activeElement).toBe(row);
    remove();
  });

  it('leaves focus that moved elsewhere while the target was not drawn yet', () => {
    const { elsewhere, show, remove } = jumpToHiddenRow();
    elsewhere.focus();
    show();
    expect(document.activeElement).toBe(elsewhere);
    remove();
  });

  // A smooth scroll can pass over the target, or older history can load above it and carry the view
  // away, after it was first seen on screen: the jump is not over until the list holds still.
  it('keeps aiming at a target that drifts off screen after first being seen, and focuses it once still', () => {
    const scroller = document.createElement('div');
    const row = document.createElement('div');
    row.tabIndex = -1;
    row.dataset.messageId = idA;
    let offset = 0;
    const box = (top: number, bottom: number) => ({ top, bottom }) as DOMRect;
    scroller.getBoundingClientRect = () => box(0, 100);
    row.getBoundingClientRect = () => box(40 + offset, 60 + offset);
    scroller.append(row);
    document.body.append(scroller);
    const focus = vi.spyOn(row, 'focus');
    const items = [messageItem(idA)];
    const virtuoso = { current: { scrollToIndex: vi.fn() } };
    const hook = renderHook(() =>
      useJumpTarget({
        items,
        virtuoso: virtuoso as never,
        scroller: { current: scroller },
        rows: new RowState(),
        reducedMotion: () => false,
      }),
    );
    act(() => {
      hook.result.current.setTarget({ id: idA, flash: false, focus: true });
    });
    scroller.scrollTop = 500;
    act(() => {
      vi.advanceTimersByTime(260); // on screen at the first look
    });
    scroller.scrollTop = 400; // still on screen, but the list is moving
    act(() => {
      vi.advanceTimersByTime(120);
    });
    expect(focus).not.toHaveBeenCalled();
    scroller.scrollTop = 200;
    offset = 900; // and then carried away
    act(() => {
      vi.advanceTimersByTime(120);
    });
    expect(focus).not.toHaveBeenCalled();
    expect(virtuoso.current.scrollToIndex).toHaveBeenLastCalledWith(
      expect.objectContaining({ behavior: 'auto' }),
    );
    offset = 0;
    act(() => {
      vi.advanceTimersByTime(500);
    });
    expect(focus).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(row);
    hook.unmount();
    scroller.remove();
  });

  it('releases the flash timer when the list unmounts', () => {
    const { hook, rows } = setup();
    act(() => {
      hook.result.current.setTarget({ id: idA, flash: true, focus: false });
    });
    act(() => {
      vi.advanceTimersByTime(50); // the animation frame runs and starts the flash
    });
    expect(rows.isFlashing(idA)).toBe(true);
    expect(vi.getTimerCount()).toBeGreaterThan(0);
    hook.unmount();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('lets a stale request clear nothing once a newer target is set', () => {
    const { hook, virtuoso } = setup();
    let first = 0;
    act(() => {
      first = hook.result.current.setTarget({ id: idA, flash: false, focus: false });
    });
    act(() => {
      hook.result.current.setTarget({ id: idB, flash: false, focus: false });
    });
    act(() => {
      hook.result.current.clearTarget(first); // the first reveal failed late
    });
    expect(hook.result.current.target?.id).toBe(idB);
    act(() => {
      vi.advanceTimersByTime(50);
    });
    expect(virtuoso.current.scrollToIndex).toHaveBeenCalledTimes(1);
    expect(virtuoso.current.scrollToIndex).toHaveBeenCalledWith(
      expect.objectContaining({ index: 1 }),
    );
  });

  it('clears the target for the latest request', () => {
    const { hook } = setup();
    let token = 0;
    act(() => {
      token = hook.result.current.setTarget({ id: idA, flash: false, focus: false });
    });
    act(() => {
      hook.result.current.clearTarget(token);
    });
    expect(hook.result.current.target).toBeNull();
  });
});

describe('useUnreadDivider', () => {
  it('measures at most once per frame however many scroll events arrive', () => {
    const el = document.createElement('div');
    const divider = document.createElement('div');
    divider.setAttribute('data-snowdrop', 'new-divider');
    el.append(divider);
    const query = vi.spyOn(el, 'querySelector');
    const items = [
      messageItem(idA),
      { type: 'new-divider', key: 'new' } as unknown as RenderItem,
      messageItem(idB),
    ];
    const { result } = renderHook(() => useUnreadDivider({ items, scroller: { current: el } }));
    expect(result.current.dividerIndex).toBe(1);
    act(() => {
      for (let i = 0; i < 20; i++) result.current.scheduleMeasure();
    });
    expect(query).not.toHaveBeenCalled();
    act(() => {
      vi.advanceTimersByTime(50);
    });
    expect(query).toHaveBeenCalledTimes(1);
    // Next frame, a new scroll burst measures again.
    act(() => {
      result.current.scheduleMeasure();
      result.current.scheduleMeasure();
      vi.advanceTimersByTime(50);
    });
    expect(query).toHaveBeenCalledTimes(2);
  });

  it('reports a divider above the rendered range when its row is not mounted', () => {
    const items = [
      messageItem(idA),
      { type: 'new-divider', key: 'new' } as unknown as RenderItem,
      messageItem(idB),
    ];
    const { result } = renderHook(() =>
      useUnreadDivider({ items, scroller: { current: document.createElement('div') } }),
    );
    expect(result.current.dividerPos).toBe('below');
    act(() => {
      result.current.rangeChanged(2);
    });
    expect(result.current.dividerPos).toBe('above');
  });
});
