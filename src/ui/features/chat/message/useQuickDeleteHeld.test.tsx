import { act, cleanup, render } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useQuickDeleteHeld } from './useQuickDeleteHeld';

function Probe() {
  return <span data-testid="quick">{useQuickDeleteHeld() ? 'held' : 'up'}</span>;
}

const state = () => document.querySelector('[data-testid="quick"]')?.textContent;
const key = (type: 'keydown' | 'keyup', init: KeyboardEventInit) => {
  act(() => {
    window.dispatchEvent(new KeyboardEvent(type, init));
  });
};

afterEach(cleanup);

describe('useQuickDeleteHeld', () => {
  it('is held only while Ctrl and Shift are both down', () => {
    render(<Probe />);
    key('keydown', { key: 'Control', ctrlKey: true });
    expect(state()).toBe('up');
    key('keydown', { key: 'Shift', ctrlKey: true, shiftKey: true });
    expect(state()).toBe('held');
    key('keyup', { key: 'Shift', ctrlKey: true, shiftKey: false });
    expect(state()).toBe('up');
  });

  it('Shift alone never holds it', () => {
    render(<Probe />);
    key('keydown', { key: 'Shift', shiftKey: true });
    expect(state()).toBe('up');
  });

  it('Meta with Shift holds it too, and Alt with them does not', () => {
    render(<Probe />);
    key('keydown', { key: 'Shift', metaKey: true, shiftKey: true });
    expect(state()).toBe('held');
    key('keydown', { key: 'Alt', metaKey: true, shiftKey: true, altKey: true });
    expect(state()).toBe('up');
  });

  it('a bar mounted while the keys stay down learns it from the next pointer move', () => {
    const first = render(<Probe />);
    key('keydown', { key: 'Shift', ctrlKey: true, shiftKey: true });
    // Ctrl+Shift+click deleted the row: its bar unmounts, the next row's mounts. No key event follows.
    first.unmount();
    render(<Probe />);
    act(() => {
      window.dispatchEvent(new PointerEvent('pointermove', { ctrlKey: true, shiftKey: true }));
    });
    expect(state()).toBe('held');
    act(() => {
      window.dispatchEvent(new PointerEvent('pointermove', { ctrlKey: true, shiftKey: false }));
    });
    expect(state()).toBe('up');
  });
});
