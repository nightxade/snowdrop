import { act, cleanup, render } from '@testing-library/react';
import { useRef } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useScrollAnchor } from './useScrollAnchor';

const ROW = 20;
const VIEW = 100;

/** A scroller of fixed-height rows; the layout is stubbed, as happy-dom has none. */
function List({ ids, resetKey = '' }: { ids: string[]; resetKey?: string }) {
  const ref = useRef<HTMLDivElement | null>(null);
  const anchor = useScrollAnchor(ref, resetKey);
  return (
    <div ref={ref} data-testid="scroller" onScroll={anchor.onScroll}>
      {ids.map((id) => (
        <div key={id} data-row-id={id} />
      ))}
    </div>
  );
}

beforeEach(() => {
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const scroller = this.closest<HTMLElement>('[data-testid="scroller"]');
    if (this.getAttribute('data-testid') === 'scroller') {
      return { top: 0, bottom: VIEW, left: 0, right: 0, width: 0, height: VIEW } as DOMRect;
    }
    const index = Array.from(scroller?.children ?? []).indexOf(this);
    const top = index * ROW - (scroller?.scrollTop ?? 0);
    return { top, bottom: top + ROW, left: 0, right: 0, width: 0, height: ROW } as DOMRect;
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const rows = (...names: string[]) => names;
const scrollerOf = (el: HTMLElement) => el.querySelector<HTMLElement>('[data-testid="scroller"]')!;

describe('useScrollAnchor', () => {
  it('keeps the rows in view in place when a row arrives above a scrolled list', () => {
    const { container, rerender } = render(
      <List ids={rows('a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j')} />,
    );
    const scroller = scrollerOf(container);
    scroller.scrollTop = 60;
    act(() => {
      scroller.dispatchEvent(new Event('scroll'));
    });
    // A row jumps from below the fold to the top: everything in view moves down one row.
    rerender(<List ids={rows('j', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i')} />);
    expect(scroller.scrollTop).toBe(60 + ROW);
  });

  it('keeps them in place when a row above leaves, and when the moving row is one in view', () => {
    const { container, rerender } = render(
      <List ids={rows('a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j')} />,
    );
    const scroller = scrollerOf(container);
    scroller.scrollTop = 60;
    act(() => {
      scroller.dispatchEvent(new Event('scroll'));
    });
    rerender(<List ids={rows('a', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j')} />);
    expect(scroller.scrollTop).toBe(60 - ROW);
    act(() => {
      scroller.dispatchEvent(new Event('scroll'));
    });
    // A row in view (the fifth, 'g') jumps to the top: the ones around it stay where they are.
    rerender(<List ids={rows('g', 'a', 'c', 'd', 'e', 'f', 'h', 'i', 'j')} />);
    expect(scroller.scrollTop).toBe(60);
  });

  it('leaves a list at the top alone, so a new top row shows', () => {
    const { container, rerender } = render(<List ids={rows('a', 'b', 'c', 'd', 'e', 'f')} />);
    const scroller = scrollerOf(container);
    rerender(<List ids={rows('f', 'a', 'b', 'c', 'd', 'e')} />);
    expect(scroller.scrollTop).toBe(0);
  });

  it('leaves a change the user made (the reset key) alone', () => {
    const { container, rerender } = render(
      <List ids={rows('a', 'b', 'c', 'd', 'e', 'f', 'g', 'h')} />,
    );
    const scroller = scrollerOf(container);
    scroller.scrollTop = 40;
    act(() => {
      scroller.dispatchEvent(new Event('scroll'));
    });
    rerender(<List ids={rows('f', 'a', 'b', 'c', 'd', 'e', 'g', 'h')} resetKey="collapsed" />);
    expect(scroller.scrollTop).toBe(40);
  });
});
