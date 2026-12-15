import { useEffect } from 'react';
import { stepZoomSetting } from '@/core/stores';
import { describeFocus, useSnowdrop } from '@/ui/hooks';
import { modalDialogOpen, runWithMenusClosed } from '@/ui/primitives';

/** A mouse wheel notch is 100 units; a step needs half that, so a light touch or a pinch still gets there. */
const WHEEL_NOTCH = 50;
const WHEEL_PAUSE_MS = 300;

export function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  if (target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement) return true;
  if (target instanceof HTMLInputElement) {
    return !['checkbox', 'radio', 'button', 'submit', 'reset', 'range', 'color'].includes(
      target.type,
    );
  }
  return false;
}

/**
 * The global keyboard listeners.
 *
 * Capture phase: plugin key layers (Vim mode) get first refusal, before the
 * focused widget's own handlers; a consumed key is prevented and stopped.
 * With no layer installed this does nothing.
 *
 * Bubble phase: the keybind dispatcher. While a modal dialog is open only `global` commands (zoom) run. With a menu
 * open, a shortcut closes the menu first and then runs (`runWithMenusClosed`). It
 * ignores events something else already handled (Radix layers preventDefault the Escape that closes them),
 * so Escape closes a menu first and only marks the conversation read when
 * nothing's open.
 */
export function useKeyboard(): void {
  const { keybinds, stores, registries } = useSnowdrop();
  useEffect(() => {
    const layers = registries.keyLayers;
    const onCapture = (event: KeyboardEvent) => {
      if (event.defaultPrevented || layers.layers().length === 0) return;
      const ctx = describeFocus(document, stores.ui.getState().modal !== null);
      if (layers.handle(event, ctx)) {
        event.preventDefault();
        event.stopPropagation();
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing) return;
      // Dialogs own the keyboard while open: nothing here acts on the app behind one (switching
      // chats, toggling panels, opening another dialog over it). Their own keys, and Esc, are theirs.
      if (stores.ui.getState().modal && event.key === 'Escape') return;
      // (Only the commands marked `global`, the zoom keys, run over a dialog.)
      const handled = keybinds.handle(event, {
        inEditable: isEditableTarget(event.target),
        defer: runWithMenusClosed,
        dialogOpen: modalDialogOpen(),
      });
      if (handled) event.preventDefault();
    };
    // Ctrl + wheel (and a trackpad pinch, which arrives as one) zooms the page one step per notch. A
    // pinch is many tiny deltas, so they add up to a notch before a step; the sum starts over after a
    // pause. The browser's own page zoom is always blocked, it would stack on ours.
    let travelled = 0;
    let lastWheel = 0;
    const onWheel = (event: WheelEvent) => {
      if (!(event.ctrlKey || event.metaKey) || event.defaultPrevented) return;
      event.preventDefault();
      if (event.timeStamp - lastWheel > WHEEL_PAUSE_MS) travelled = 0;
      lastWheel = event.timeStamp;
      travelled += event.deltaY;
      if (Math.abs(travelled) < WHEEL_NOTCH) return;
      // Wheel up (negative) zooms in, as in a browser.
      const direction = travelled < 0 ? 1 : -1;
      travelled = 0;
      stepZoomSetting(stores, direction);
    };
    window.addEventListener('keydown', onCapture, true);
    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('wheel', onWheel, { passive: false });
    return () => {
      window.removeEventListener('keydown', onCapture, true);
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('wheel', onWheel);
    };
  }, [keybinds, stores, registries]);
}
