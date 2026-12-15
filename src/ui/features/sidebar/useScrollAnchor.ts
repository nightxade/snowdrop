import { useLayoutEffect, useRef, type RefObject, type UIEvent } from 'react';

interface Seen {
  id: string;
  /** Where the row sits in the scrolled content (its top, from the content's top). */
  pos: number;
  full: boolean;
}

interface Snapshot {
  scrollTop: number;
  rows: Seen[];
}

/**
 * Window px per layout px at the scroller: the page's zoom (`html { zoom }`). Rects are in window px
 * while `scrollTop` is in layout px, so every rect distance is divided by this before it is added to one.
 */
function scaleOf(scroller: HTMLElement): number {
  const shown = scroller.getBoundingClientRect().height;
  return shown > 0 && scroller.clientHeight > 0 ? shown / scroller.clientHeight : 1;
}

/** The rows in view, fully visible ones first (each group in list order). */
function measure(scroller: HTMLElement): Snapshot {
  const box = scroller.getBoundingClientRect();
  const scale = scaleOf(scroller);
  const rows: Seen[] = [];
  for (const el of scroller.querySelectorAll<HTMLElement>('[data-row-id]')) {
    const rect = el.getBoundingClientRect();
    if (rect.top >= box.bottom) break;
    if (rect.bottom <= box.top) continue;
    rows.push({
      id: el.dataset.rowId ?? '',
      pos: (rect.top - box.top) / scale + scroller.scrollTop,
      full: rect.top >= box.top && rect.bottom <= box.bottom,
    });
  }
  return {
    scrollTop: scroller.scrollTop,
    rows: [...rows.filter((r) => r.full), ...rows.filter((r) => !r.full)],
  };
}

/**
 * How far the rows that were in view have moved in the content. A row that moved by itself (a chat
 * that was in view jumping to the top) is the odd one out: the shift most of them share wins, the
 * first fully visible row deciding a tie.
 */
function shiftOf(scroller: HTMLElement, rows: readonly Seen[]): number {
  const box = scroller.getBoundingClientRect();
  const scale = scaleOf(scroller);
  const tally = new Map<number, number>();
  let best = 0;
  let bestCount = 0;
  for (const row of rows) {
    const el = scroller.querySelector<HTMLElement>(`[data-row-id="${CSS.escape(row.id)}"]`);
    if (!el) continue;
    const delta = Math.round(
      (el.getBoundingClientRect().top - box.top) / scale + scroller.scrollTop - row.pos,
    );
    const count = (tally.get(delta) ?? 0) + 1;
    tally.set(delta, count);
    if (count > bestCount) {
      best = delta;
      bestCount = count;
    }
  }
  return best;
}

/**
 * Keeps the rows a scrolled list shows where they are when rows come, go or move above them (a
 * chat below the fold gets a message and jumps to the top): `scrollTop` follows the shift in the
 * layout effect, before paint, so nothing flickers. At the top (scrollTop 0) nothing is
 * compensated, so a new top row shows. `resetKey` changes when the rows change by the user's own
 * doing (a section collapsed, the archive opened): that render is left alone.
 */
export function useScrollAnchor(
  ref: RefObject<HTMLDivElement | null>,
  resetKey: string,
): { onScroll: (event: UIEvent<HTMLDivElement>) => void } {
  const seen = useRef<Snapshot | null>(null);
  const lastKey = useRef(resetKey);
  useLayoutEffect(() => {
    const scroller = ref.current;
    if (!scroller) return;
    const before = seen.current;
    const reset = lastKey.current !== resetKey;
    lastKey.current = resetKey;
    if (before && !reset && before.scrollTop > 0) {
      const delta = shiftOf(scroller, before.rows);
      if (delta !== 0) scroller.scrollTop = before.scrollTop + delta;
    }
    seen.current = measure(scroller);
  });
  return {
    onScroll: (event) => {
      seen.current = measure(event.currentTarget);
    },
  };
}
