/** TEMPORARY DIAGNOSTIC (DECISIONS C3a): connects `EndWatch` to the list, and goes with it. */
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { isPendingMessageId, type RenderItem } from '@/core/domain';
import { createLogger } from '@/core/lib';
import type { BottomPin } from './bottomPin';
import { EndWatch, noteScrollCalls, type EndState } from './endWatch';

const log = createLogger('ui');

/** What the record says about the list, as of the latest render. */
export interface EndWatchView {
  pin: BottomPin;
  scroller: () => HTMLElement | null;
  present: boolean;
  atBottom: boolean;
  items: readonly RenderItem[];
  firstItemIndex: number;
  epoch: number;
}

interface Newest {
  epoch: number;
  key: string | undefined;
  pending: boolean;
  firstItemIndex: number;
}

/** The list as it was last rendered, read when an event is recorded. */
class Source {
  private view: EndWatchView | null = null;

  update(view: EndWatchView): void {
    this.view = view;
  }

  state(): EndState | null {
    const el = this.view?.scroller();
    if (!this.view || !el) return null;
    const { pin, present, atBottom, items } = this.view;
    return {
      top: el.scrollTop,
      height: el.scrollHeight,
      client: el.clientHeight,
      stuck: pin.isStuck,
      following: pin.isFollowing,
      heldAway: pin.isHeldAway,
      present,
      rows: items.length,
      atBottom,
      // Only the record reads these: a style lookup is not worth making for every event.
      get zoom() {
        return Number(getComputedStyle(document.documentElement).zoom) || 1;
      },
      get dpr() {
        return window.devicePixelRatio;
      },
    };
  }
}

export function useEndWatch(view: EndWatchView) {
  const [source] = useState(() => new Source());
  // Before any effect or event that records: a layout effect declared ahead of the list's own.
  useLayoutEffect(() => {
    source.update(view);
  });
  const [watch] = useState(
    () =>
      new EndWatch(
        () => source.state(),
        (line) => {
          log.warn(line);
        },
      ),
  );

  // The window, and any pointer button: a drag that began outside the list scrolls it too.
  useEffect(() => {
    const press = () => {
      watch.press();
    };
    const release = () => {
      watch.release();
    };
    const move = (e: PointerEvent) => {
      // A release the page never got (a native menu or drag took it).
      if (e.buttons === 0) watch.release();
    };
    const blur = () => {
      watch.release();
      watch.away('blur');
    };
    const focus = () => {
      watch.note('focus');
    };
    const visibility = () => {
      if (document.visibilityState === 'hidden') watch.away('hidden');
      else watch.note('shown');
    };
    const onDocument = [
      ['pointerdown', press],
      ['pointerup', release],
      ['pointercancel', release],
      ['dragend', release],
      ['pointermove', move],
      ['visibilitychange', visibility],
    ] as const;
    for (const [type, fn] of onDocument)
      document.addEventListener(type, fn as EventListener, { capture: true, passive: true });
    window.addEventListener('blur', blur);
    window.addEventListener('focus', focus);
    return () => {
      for (const [type, fn] of onDocument)
        document.removeEventListener(type, fn as EventListener, { capture: true });
      window.removeEventListener('blur', blur);
      window.removeEventListener('focus', focus);
      watch.dispose();
    };
  }, [watch]);

  // Heights the virtualiser does not report: the rendered list and what wraps it.
  // (The virtualiser gives its list a new ref on every render, so the same element comes and goes: to stop
  // watching it each time would lose what that very render changed.)
  const watched = useRef<{ el: HTMLElement; stop: () => void } | null>(null);
  const observeLog = useCallback(
    (el: HTMLElement | null) => {
      if (!el || el === watched.current?.el || typeof ResizeObserver === 'undefined') return;
      watched.current?.stop();
      const sizes = new ResizeObserver(() => {
        watch.changed('log-resize');
      });
      sizes.observe(el, { box: 'border-box' });
      if (el.parentElement) sizes.observe(el.parentElement, { box: 'border-box' });
      const redraws = new MutationObserver(() => {
        watch.redrawn();
      });
      redraws.observe(el, { childList: true, characterData: true, subtree: true });
      const stop = () => {
        sizes.disconnect();
        redraws.disconnect();
      };
      watched.current = { el, stop };
    },
    [watch],
  );

  // Who asks for a scroll. The scroller is another element after a remount.
  const calls = useRef<{ el: HTMLElement; release: () => void } | null>(null);
  useEffect(() => {
    const el = view.scroller();
    if (el === (calls.current?.el ?? null)) return;
    calls.current?.release();
    calls.current = el && { el, release: noteScrollCalls(el, watch) };
  });
  useEffect(
    () => () => {
      calls.current?.release();
      calls.current = null;
      watched.current?.stop();
      watched.current = null;
    },
    [],
  );

  // What happened to the rows: an arrival, an own send, its row swapping, older history.
  const { items, firstItemIndex, epoch, present } = view;
  const seen = useRef<Newest | null>(null);
  useEffect(() => {
    const last = items.at(-1);
    const key = last?.key;
    const pending = last?.type === 'message' && isPendingMessageId(last.id);
    const previous = seen.current;
    seen.current = { epoch, key, pending, firstItemIndex };
    if (previous?.epoch !== epoch) return;
    if (firstItemIndex < previous.firstItemIndex) watch.note('prepend');
    if (previous.key === key) {
      if (previous.pending && !pending) watch.note('row-swap');
    } else if (pending) {
      watch.fresh('own-send');
      if (present) watch.sent('send-follow');
    } else {
      watch.fresh('arrival');
    }
  }, [items, firstItemIndex, epoch, present, watch]);

  return { watch, observeLog };
}
