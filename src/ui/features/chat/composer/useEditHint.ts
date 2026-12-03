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
    const remember = (e: Event) => {
      const inputType = (e as InputEvent).inputType;
      before.current = {
        start: el.selectionStart,
        end: el.selectionEnd,
        ...(typeof inputType === 'string' && inputType !== '' ? { inputType } : {}),
      };
    };
    el.addEventListener('beforeinput', remember);
    return () => {
      el.removeEventListener('beforeinput', remember);
    };
  }, [el]);
  return useCallback((target) => {
    const held = before.current;
    before.current = null;
    return held ? { kind: 'selection', ...held, caret: target.selectionStart } : undefined;
  }, []);
}
