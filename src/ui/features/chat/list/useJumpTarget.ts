import { useCallback, useEffect, useRef, useState, type RefObject } from 'react';
import type { VirtuosoHandle } from 'react-virtuoso';
import type { MessageId, RenderItem } from '@/core/domain';
import type { RowState } from './rowState';

export interface JumpTarget {
  id: MessageId;
  flash: boolean;
  focus: boolean;
}

const FLASH_MS = 1600;
/** After the (possibly smooth) scroll has rendered the row. */
const FOCUS_DELAY_MS = 350;
/** How often, and for how long in all, the jump checks that the target is on screen and re-aims. */
const SETTLE_RETRY_MS = 120;
const SETTLE_GIVE_UP_MS = 4000;

/** Whether the middle of the row is inside the scroller's visible area. */
function centreIsShown(row: HTMLElement, scroller: HTMLElement): boolean {
  const r = row.getBoundingClientRect();
  const s = scroller.getBoundingClientRect();
  const middle = (r.top + r.bottom) / 2;
  return middle >= s.top && middle <= s.bottom;
}

interface Options {
  items: readonly RenderItem[];
  virtuoso: RefObject<VirtuosoHandle | null>;
  scroller: RefObject<HTMLElement | null>;
  rows: RowState;
  reducedMotion: () => boolean;
  /** Called before each scroll to the target. */
  onMove?: () => void;
}

/**
 * The jump-to-message lifecycle: the pending target, the scroll once it is
 * loaded, its flash and its (cancellable) focus. Every timer is released by
 * one cleanup. Each target is tagged with a sequence number so a stale
 * request (a reveal that failed after a newer one took over) cannot clear
 * the newer target.
 */
export function useJumpTarget({ items, virtuoso, scroller, rows, reducedMotion, onMove }: Options) {
  const move = useRef(onMove);
  useEffect(() => {
    move.current = onMove;
  });
  const [target, setTargetState] = useState<JumpTarget | null>(null);
  const sequence = useRef(0);
  // The latest scheduled focus-after-scroll, so a second "jump to" within
  // 350ms can cancel the first one instead of letting it land on a stale row.
  const pendingFocus = useRef<{ id: MessageId; timer: ReturnType<typeof setTimeout> } | null>(null);
  const flashTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const itemsRef = useRef(items);
  useEffect(() => {
    itemsRef.current = items;
  }, [items]);

  /** Sets the target and returns its sequence token. */
  const setTarget = useCallback((next: JumpTarget): number => {
    sequence.current += 1;
    setTargetState(next);
    return sequence.current;
  }, []);

  /** Clears the target only if `token` is still the latest request. */
  const clearTarget = useCallback((token: number) => {
    if (token === sequence.current) setTargetState(null);
  }, []);

  // A pending jump whose target is now loaded: scroll to it, flash it, maybe focus it.
  useEffect(() => {
    if (!target) return;
    const index = items.findIndex((it) => 'id' in it && it.id === target.id);
    if (index < 0) return;
    const { id, flash, focus } = target;
    const frame = requestAnimationFrame(() => {
      move.current?.();
      virtuoso.current?.scrollToIndex({
        index,
        align: 'center',
        behavior: reducedMotion() ? 'auto' : 'smooth',
      });
      if (flash) {
        rows.flash(id);
        if (flashTimer.current) clearTimeout(flashTimer.current);
        flashTimer.current = setTimeout(() => {
          flashTimer.current = null;
          if (rows.isFlashing(id)) rows.flash(null);
        }, FLASH_MS);
      }
      if (focus) rows.setActive(id);
      // Rows far from where the list was have only estimated heights until they are rendered and
      // measured, so the scroll above can land short of (or past) the target. Look again until the
      // target is on screen, re-aiming at it, then focus it. A reader who scrolls meanwhile is left
      // where they went. Superseded by the next jump.
      if (pendingFocus.current) clearTimeout(pendingFocus.current.timer);
      const startedAt = Date.now();
      const el = scroller.current;
      let reader = false;
      const stop = () => {
        reader = true;
      };
      const readerEvents = ['wheel', 'touchmove', 'keydown', 'pointerdown'] as const;
      for (const e of readerEvents) el?.addEventListener(e, stop, { once: true, passive: true });
      const release = () => {
        for (const e of readerEvents) el?.removeEventListener(e, stop);
      };
      let timer: ReturnType<typeof setTimeout>;
      /** What had focus when the target was first found on screen but not drawn yet. */
      let heldBy: Element | null | undefined;
      const retry = () => {
        timer = setTimeout(step, SETTLE_RETRY_MS);
        pendingFocus.current = { id, timer };
      };
      /** Where the list was at the last look with the target on screen. */
      let seen: string | undefined;
      const place = (at: number) => `${String(el?.scrollTop)}:${String(at)}`;
      const indexNow = () => itemsRef.current.findIndex((it) => 'id' in it && it.id === id);
      const rowNow = () => el?.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(id)}"]`);
      /** One look before the first step, without acting, so a list already still is done then. */
      const glance = () => {
        if (pendingFocus.current?.id !== id || pendingFocus.current.timer !== timer) {
          release();
          return;
        }
        const row = rowNow();
        if (row && el && centreIsShown(row, el)) seen = place(indexNow());
        retry();
      };
      const step = () => {
        if (pendingFocus.current?.id !== id || pendingFocus.current.timer !== timer) {
          release();
          return;
        }
        const row = rowNow();
        const waited = Date.now() - startedAt;
        const at = indexNow();
        if (!reader && waited < SETTLE_GIVE_UP_MS) {
          if (!(row && el && centreIsShown(row, el))) {
            seen = undefined;
            if (at >= 0) {
              move.current?.();
              virtuoso.current?.scrollToIndex({ index: at, align: 'center', behavior: 'auto' });
            }
            retry();
            return;
          }
          // On screen once is not enough: a smooth scroll may still be passing, and older history
          // loading above the target (it moves the target's index) can carry the view away.
          const now = place(at);
          if (now !== seen) {
            seen = now;
            retry();
            return;
          }
        }
        // A list remounted for the jump keeps its rows `visibility: hidden` (placed, but not
        // drawn) until it has scrolled there, and `focus()` on a hidden row does nothing.
        const wanted = focus && !reader && row !== null && row !== undefined;
        if (wanted && waited < SETTLE_GIVE_UP_MS && getComputedStyle(row).visibility === 'hidden') {
          heldBy ??= document.activeElement;
          retry();
          return;
        }
        release();
        pendingFocus.current = null;
        if (!wanted) return;
        // Focus put somewhere else during that wait stays there.
        const active = document.activeElement;
        if (heldBy !== undefined && active !== heldBy && active !== document.body) return;
        row.focus({ preventScroll: true });
      };
      timer = setTimeout(glance, FOCUS_DELAY_MS - SETTLE_RETRY_MS);
      pendingFocus.current = { id, timer };
      setTargetState(null);
    });
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [target, items, rows, virtuoso, scroller, reducedMotion]);

  // Release any still-pending timer if the list unmounts first.
  useEffect(
    () => () => {
      if (pendingFocus.current) clearTimeout(pendingFocus.current.timer);
      if (flashTimer.current) clearTimeout(flashTimer.current);
    },
    [],
  );

  return { target, setTarget, clearTarget };
}
