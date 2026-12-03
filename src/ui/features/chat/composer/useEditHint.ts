import { useCallback, useEffect, useRef } from 'react';
import type { EditHint } from './mentionTokens';

/**
 * Remembers where the selection was when the browser was about to change a textarea (`beforeinput`),
 * so the change handler can say what range the edit replaced instead of guessing from the two texts.
 * `take` returns the hint for the change that just happened (once), or undefined if there was none.
 */
export function useEditHint(
  el: HTMLTextAreaElement | null,
): (target: HTMLTextAreaElement) => EditHint | undefined {
  const before = useRef<{ start: number; end: number; inputType?: string } | null>(null);
  useEffect(() => {
    if (!el) return;
    let forget: ReturnType<typeof setTimeout> | undefined;
    const remember = (e: Event) => {
      const inputType = (e as InputEvent).inputType;
      before.current = {
        start: el.selectionStart,
        end: el.selectionEnd,
        ...(typeof inputType === 'string' && inputType !== '' ? { inputType } : {}),
      };
      // The input event follows in the same task, and `take` clears the hint there. One that never
      // comes (the browser event was cancelled) must not apply to a later change made from code.
      clearTimeout(forget);
      forget = setTimeout(() => {
        before.current = null;
      }, 0);
    };
    el.addEventListener('beforeinput', remember);
    return () => {
      clearTimeout(forget);
      el.removeEventListener('beforeinput', remember);
    };
  }, [el]);
  return useCallback((target) => {
    const held = before.current;
    before.current = null;
    return held ? { kind: 'selection', ...held, caret: target.selectionStart } : undefined;
  }, []);
}
