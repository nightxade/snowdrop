import { useCallback, useLayoutEffect, useRef } from 'react';

/** As long as desktops allow between the two clicks of a double-click. */
export const STRAY_CLICK_MS = 400;

/**
 * Tells a click meant to dismiss a layer from one aimed at whatever was there before it opened: the
 * second click of a double-click, or the left click after a menu item was already picked by letting
 * go of the right button over it. The returned function is true for a click that soon after opening.
 */
export function useStrayClick(open: boolean): (event: Pick<Event, 'timeStamp'>) => boolean {
  const openedAt = useRef(0);
  useLayoutEffect(() => {
    if (open) openedAt.current = performance.now();
  }, [open]);
  // When the click was made, not when a busy page got round to it.
  return useCallback((event) => event.timeStamp - openedAt.current < STRAY_CLICK_MS, []);
}
