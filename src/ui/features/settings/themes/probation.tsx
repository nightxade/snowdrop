import { useCallback, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';

/** Styles that could hide everything apply on probation: this long to keep them. */
export const PROBATION_SECONDS = 10;

export type RevertCause = 'revert' | 'timeout' | 'leave';

interface Running<T> {
  data: T;
  secondsLeft: number;
}

/**
 * Something applied on probation (T2, T-series Custom CSS): it stays only on Keep. The countdown
 * reverts with no click, so even styles that hide the bar can't stick, and leaving the page (another
 * settings page, a search, closing Settings) counts as not keeping it. `begin` starts or restarts the
 * countdown; `data` is whatever `onRevert` needs to put things back.
 */
export function useProbation<T>(onRevert: (data: T, cause: RevertCause) => void) {
  const [running, setRunning] = useState<Running<T> | null>(null);
  const revertRef = useRef(onRevert);
  useEffect(() => {
    revertRef.current = onRevert;
  });
  // The live trial for the unmount cleanup, which only sees the first render's closure.
  const pending = useRef<Running<T> | null>(null);
  useEffect(() => {
    pending.current = running;
  }, [running]);

  useEffect(() => {
    if (!running) return;
    const timer = setTimeout(() => {
      if (running.secondsLeft <= 1) {
        pending.current = null;
        setRunning(null);
        revertRef.current(running.data, 'timeout');
      } else setRunning({ ...running, secondsLeft: running.secondsLeft - 1 });
    }, 1000);
    return () => {
      clearTimeout(timer);
    };
  }, [running]);

  useEffect(
    () => () => {
      if (pending.current) revertRef.current(pending.current.data, 'leave');
    },
    [],
  );

  return {
    running,
    /** What is on probation right now, if anything (readable in a cleanup or a stale closure). */
    current: (): T | null => pending.current?.data ?? null,
    begin: (data: T) => {
      pending.current = { data, secondsLeft: PROBATION_SECONDS };
      setRunning({ data, secondsLeft: PROBATION_SECONDS });
    },
    /** The user kept it, or it was settled some other way: no revert. */
    end: () => {
      pending.current = null;
      setRunning(null);
    },
    /** The user's Revert: reverts now. */
    revert: () => {
      const current = pending.current;
      pending.current = null;
      setRunning(null);
      if (current) revertRef.current(current.data, 'revert');
    },
  };
}

/**
 * What the host element's inline style pins, all `!important` (inline `!important` beats every author
 * rule, animations included), after `all: initial` has reset everything else. The CSS on trial can
 * target the host, but it can't hide, move, recolour or cover-with-a-filter the bar.
 */
export const HOST_STYLE: ReadonlyArray<readonly [string, string]> = [
  ['all', 'initial'],
  ['display', 'block'],
  ['position', 'fixed'],
  ['top', '20px'],
  ['right', 'auto'],
  ['bottom', 'auto'],
  ['left', '50%'],
  ['z-index', '2147483647'],
  ['visibility', 'visible'],
  ['opacity', '1'],
  ['transform', 'translateX(-50%)'],
  ['filter', 'none'],
  ['clip-path', 'none'],
  ['pointer-events', 'auto'],
  ['font-size', '14px'],
  ['color', 'CanvasText'],
  ['content-visibility', 'visible'],
  ['contain', 'none'],
  ['direction', 'ltr'],
];

/**
 * The bar's own styles, inside its shadow root, so no stylesheet of the page reaches them. Plain system
 * colours (not the app's tokens, which the CSS on trial can redefine), so the bar reads on any theme:
 * `color-scheme: light dark` makes them follow the OS.
 */
export const SHADOW_STYLE = `
.bar {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 8px 8px 16px;
  border: 1px solid CanvasText;
  border-radius: 10px;
  background: Canvas;
  color: CanvasText;
  color-scheme: light dark;
  font: 500 14px/1.3 system-ui, sans-serif;
}
button {
  height: 28px;
  padding: 0 12px;
  border: 1px solid CanvasText;
  border-radius: 6px;
  background: ButtonFace;
  color: ButtonText;
  font: inherit;
  font-weight: 600;
  cursor: pointer;
}
button[data-keep] {
  border-color: Highlight;
  background: Highlight;
  color: HighlightText;
}
button:focus-visible {
  outline: 2px solid Highlight;
  outline-offset: 2px;
}
`;

/** Closed in the real app; open in dev, tests and the journey build, where something has to look inside. */
export function shadowMode(env: { PROD: boolean; MODE: string }): 'open' | 'closed' {
  return env.PROD && env.MODE !== 'journey' ? 'closed' : 'open';
}

const roots = new WeakMap<HTMLElement, ShadowRoot>();

/** Pins the host's inline style and gives it its shadow root (once). */
export function lockHost(host: HTMLElement): ShadowRoot {
  for (const [name, value] of HOST_STYLE) host.style.setProperty(name, value, 'important');
  let root = roots.get(host);
  if (!root) {
    root = host.attachShadow({ mode: shadowMode(import.meta.env) });
    roots.set(host, root);
  }
  return root;
}

/**
 * The bar over the page: a question, the countdown, Keep and Revert. It lives in a shadow root on a
 * host whose inline style the CSS on trial can't override (T19): that CSS can't hide, relabel or move
 * it. Another element covering the host (a full-window overlay with an equal z-index later in the page)
 * isn't prevented; the countdown reverting by itself is what covers that.
 */
export function ProbationBar({
  question,
  secondsLeft,
  onKeep,
  onRevert,
}: {
  question: string;
  secondsLeft: number;
  onKeep: () => void;
  onRevert: () => void;
}) {
  const [root, setRoot] = useState<ShadowRoot | null>(null);
  const attach = useCallback((host: HTMLDivElement | null) => {
    if (host) setRoot(lockHost(host));
  }, []);
  return (
    <div ref={attach} data-probation-host="">
      {root &&
        createPortal(
          <>
            <style>{SHADOW_STYLE}</style>
            <div className="bar" role="alertdialog" aria-label={question}>
              <span>
                {question} Reverting in {secondsLeft}s
              </span>
              <button type="button" data-keep="" data-autofocus="" onClick={onKeep}>
                Keep
              </button>
              <button type="button" onClick={onRevert}>
                Revert
              </button>
            </div>
          </>,
          root,
        )}
    </div>
  );
}
