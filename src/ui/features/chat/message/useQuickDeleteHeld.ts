import { useSyncExternalStore } from 'react';

/**
 * Whether the quick-delete chord is held: Ctrl (or Meta) with Shift, never Shift alone. One shared
 * set of window listeners, attached only while some component (the active hover bar) cares.
 *
 * A held key sends no further key events, so pointer events (which carry the modifier state too)
 * keep it current: after a Ctrl+Shift+click delete unmounts the last hover bar, the next row's bar
 * learns the keys are still down as soon as the pointer moves onto it.
 */
let held = false;
const listeners = new Set<() => void>();

function set(next: boolean): void {
  if (held === next) return;
  held = next;
  for (const fn of listeners) fn();
}

/** The chord itself, as the key press and the bar both read it (Alt too would be another chord). */
export function isQuickDelete(
  e: Pick<KeyboardEvent, 'ctrlKey' | 'metaKey' | 'shiftKey' | 'altKey'>,
) {
  return (e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey;
}

const onInput = (e: KeyboardEvent | PointerEvent) => {
  set(isQuickDelete(e));
};
const onBlur = () => {
  set(false);
};

function subscribe(fn: () => void): () => void {
  if (listeners.size === 0) {
    window.addEventListener('keydown', onInput);
    window.addEventListener('keyup', onInput);
    window.addEventListener('pointermove', onInput, { passive: true });
    window.addEventListener('pointerdown', onInput);
    window.addEventListener('blur', onBlur);
  }
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
    if (listeners.size === 0) {
      window.removeEventListener('keydown', onInput);
      window.removeEventListener('keyup', onInput);
      window.removeEventListener('pointermove', onInput);
      window.removeEventListener('pointerdown', onInput);
      window.removeEventListener('blur', onBlur);
      held = false;
    }
  };
}

export function useQuickDeleteHeld(): boolean {
  return useSyncExternalStore(
    subscribe,
    () => held,
    () => false,
  );
}
