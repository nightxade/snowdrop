let lastInputWasKey = false;

if (typeof window !== 'undefined') {
  window.addEventListener('keydown', () => (lastInputWasKey = true), true);
  window.addEventListener('pointerdown', () => (lastInputWasKey = false), true);
}

/**
 * Whether focus on `el` came from the keyboard. `:focus-visible` alone is not enough: WebKitGTK 2.52
 * (Ubuntu 24.04) says no to focus a script moves after a key press, once the mouse has been used.
 */
export function isKeyboardFocus(el: Element): boolean {
  return lastInputWasKey || el.matches(':focus-visible');
}
