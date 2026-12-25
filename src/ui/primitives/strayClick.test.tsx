import { act, cleanup, createEvent, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { Drawer } from './Drawer';
import { Lightbox } from './Lightbox';
import { Modal } from './Modal';
import { STRAY_CLICK_MS } from './strayClick';
import { TooltipProvider } from './Tooltip';

afterEach(cleanup);

/** A click on `target` that happened `ms` after now. */
function clickAt(target: Element, ms: number) {
  const at = performance.now() + ms;
  for (const make of [createEvent.pointerDown, createEvent.pointerUp, createEvent.click]) {
    const event = make(target, { button: 0 });
    Object.defineProperty(event, 'timeStamp', { value: at });
    fireEvent(target, event);
  }
}

/** Radix listens for outside presses from the next task on. */
const listening = () => act(() => new Promise((resolve) => setTimeout(resolve, 5)));

const cases = [
  {
    name: 'Modal',
    ui: (close: () => void) => <Modal open onOpenChange={close} title="Message details" />,
    outside: () => document.body,
  },
  {
    name: 'Drawer',
    ui: (close: () => void) => (
      <Drawer open onOpenChange={close} label="Navigation">
        <p>Chats</p>
      </Drawer>
    ),
    outside: () => document.body,
  },
  {
    name: 'Lightbox',
    ui: (close: () => void) => (
      <TooltipProvider>
        <Lightbox
          open
          onOpenChange={close}
          items={[{ src: 'a.png', alt: 'A photo', kind: 'image' }]}
          index={0}
          onIndexChange={vi.fn()}
        />
      </TooltipProvider>
    ),
    outside: () => screen.getByRole('img', { name: 'A photo' }).parentElement!,
  },
];

describe.each(cases)('$name: a click outside', ({ ui, outside }) => {
  it('is ignored right after opening (the second click of a double-click, aimed at what opened it)', async () => {
    const close = vi.fn();
    render(ui(close));
    await listening();
    clickAt(outside(), 100);
    await listening();
    expect(close).not.toHaveBeenCalled();
  });

  it('closes it once it has been on screen', async () => {
    const close = vi.fn();
    render(ui(close));
    await listening();
    clickAt(outside(), STRAY_CLICK_MS + 50);
    await listening();
    expect(close).toHaveBeenCalledWith(false);
  });
});
