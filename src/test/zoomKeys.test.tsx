import { act, cleanup, fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { bootDemo, disposeAll, key, settle, setViewport } from './bootDemo';

beforeEach(() => {
  setViewport(1440);
});

afterEach(async () => {
  cleanup();
  await disposeAll();
});

const zoomOf = (s: Awaited<ReturnType<typeof bootDemo>>) =>
  s.stores.settings.getState().appearance.zoom;

describe('zoom keys', () => {
  it('zoom in, out and reset by the browser keys, and show the level briefly', async () => {
    const snowdrop = await bootDemo();
    expect(zoomOf(snowdrop)).toBe(1);
    key({ key: '=', code: 'Equal', ctrlKey: true }, window);
    expect(zoomOf(snowdrop)).toBe(1.1);
    expect(screen.getByRole('status', { name: 'Zoom' }).textContent).toBe('110%');
    key({ key: '+', code: 'Equal', ctrlKey: true, shiftKey: true }, window);
    expect(zoomOf(snowdrop)).toBe(1.25);
    key({ key: '+', code: 'NumpadAdd', ctrlKey: true }, window);
    expect(zoomOf(snowdrop)).toBe(1.5);
    key({ key: '-', code: 'Minus', ctrlKey: true }, window);
    expect(zoomOf(snowdrop)).toBe(1.25);
    key({ key: '0', code: 'Digit0', ctrlKey: true }, window);
    expect(zoomOf(snowdrop)).toBe(1);
    expect(screen.getByRole('status', { name: 'Zoom' }).textContent).toBe('100%');
  });

  it('prevent the browser’s own zoom and work with focus in the composer', async () => {
    const snowdrop = await bootDemo();
    const conversation = Object.values(snowdrop.stores.conversations.getState().byId)[0]!;
    act(() => {
      snowdrop.stores.ui.getState().selectConversation(conversation.id);
    });
    await settle();
    const input = document.querySelector<HTMLTextAreaElement>(
      '[data-snowdrop="composer"] textarea',
    );
    expect(input).not.toBeNull();
    act(() => {
      input!.focus();
    });
    const event = new KeyboardEvent('keydown', {
      key: '=',
      code: 'Equal',
      ctrlKey: true,
      bubbles: true,
      cancelable: true,
    });
    act(() => {
      input!.dispatchEvent(event);
    });
    expect(event.defaultPrevented).toBe(true);
    expect(zoomOf(snowdrop)).toBe(1.1);
  });

  it('work over Settings, where the Zoom dropdown is', async () => {
    const snowdrop = await bootDemo();
    act(() => {
      snowdrop.stores.ui.getState().openModal({ type: 'settings', props: { page: 'appearance' } });
    });
    await settle();
    key({ key: '-', code: 'Minus', ctrlKey: true });
    expect(zoomOf(snowdrop)).toBe(0.9);
  });

  it('stop at the ends of the range', async () => {
    const snowdrop = await bootDemo();
    act(() => {
      snowdrop.stores.settings.getState().update('appearance', { zoom: 2 });
    });
    key({ key: '=', code: 'Equal', ctrlKey: true }, window);
    expect(zoomOf(snowdrop)).toBe(2);
  });

  it('leave other Ctrl chords alone', async () => {
    const snowdrop = await bootDemo();
    key({ key: '=', code: 'Equal' }, window);
    key({ key: '-', code: 'Minus', ctrlKey: true, altKey: true }, window);
    expect(zoomOf(snowdrop)).toBe(1);
  });
});

describe('Ctrl + wheel', () => {
  const wheel = (init: WheelEventInit) => {
    const event = new WheelEvent('wheel', { bubbles: true, cancelable: true, ...init });
    // happy-dom's WheelEvent drops the modifier flags.
    if (init.ctrlKey) Object.defineProperty(event, 'ctrlKey', { value: true });
    act(() => {
      window.dispatchEvent(event);
    });
    return event;
  };

  it('zooms one step per notch, wheel up in and wheel down out, and blocks the browser zoom', async () => {
    const snowdrop = await bootDemo();
    const up = wheel({ ctrlKey: true, deltaY: -100 });
    expect(up.defaultPrevented).toBe(true);
    expect(zoomOf(snowdrop)).toBe(1.1);
    wheel({ ctrlKey: true, deltaY: 100 });
    wheel({ ctrlKey: true, deltaY: 100 });
    expect(zoomOf(snowdrop)).toBe(0.9);
  });

  it('adds up the small deltas of a pinch before it takes a step', async () => {
    const snowdrop = await bootDemo();
    for (let i = 0; i < 4; i++) wheel({ ctrlKey: true, deltaY: -10 });
    expect(zoomOf(snowdrop)).toBe(1);
    wheel({ ctrlKey: true, deltaY: -10 });
    expect(zoomOf(snowdrop)).toBe(1.1);
  });

  it('leaves a plain wheel alone', async () => {
    const snowdrop = await bootDemo();
    const event = wheel({ deltaY: -100 });
    expect(event.defaultPrevented).toBe(false);
    expect(zoomOf(snowdrop)).toBe(1);
    fireEvent.wheel(document.body, { deltaY: -100 });
    expect(zoomOf(snowdrop)).toBe(1);
  });
});
