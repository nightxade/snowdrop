import { afterEach, expect, it, vi } from 'vitest';
import { isKeyboardFocus } from './keyboardFocus';

afterEach(() => {
  document.body.replaceChildren();
});

function button() {
  const el = document.createElement('button');
  document.body.append(el);
  return el;
}

/** An engine that never calls a script's focus "visible", as WebKitGTK 2.52 does after a click. */
function neverVisible(el: Element) {
  vi.spyOn(el, 'matches').mockReturnValue(false);
  return el;
}

it('counts focus a key press led to, whatever the engine says', () => {
  const el = neverVisible(button());
  document.body.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  expect(isKeyboardFocus(el)).toBe(false);
  document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  expect(isKeyboardFocus(el)).toBe(true);
  document.body.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  expect(isKeyboardFocus(el)).toBe(false);
});

it('hears a key even when a handler stops it', () => {
  const el = neverVisible(button());
  const field = button();
  field.addEventListener('keydown', (e) => {
    e.stopPropagation();
  });
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  expect(isKeyboardFocus(el)).toBe(true);
});
