import { act, cleanup, fireEvent, screen } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { Lightbox } from './Lightbox';

afterEach(cleanup);

const items = [{ src: 'blob:a', kind: 'image' as const, alt: 'photo' }];

function Harness({ initial }: { initial: boolean }) {
  const [open, setOpen] = useState(initial);
  return (
    <>
      <button
        type="button"
        onClick={() => {
          setOpen((o) => !o);
        }}
      >
        toggle
      </button>
      <Lightbox
        items={items}
        index={0}
        onIndexChange={vi.fn()}
        open={open}
        onOpenChange={setOpen}
      />
    </>
  );
}

describe('Lightbox covers the chat', () => {
  it('tells the ui store while it is open, so the chat behind it is not looked at (N4)', async () => {
    const snowdrop = await bootSnowdrop();
    const covers = () => snowdrop.stores.ui.getState().covers;
    renderWithSnowdrop(snowdrop, <Harness initial={false} />);
    expect(covers()).toBe(0);
    act(() => {
      fireEvent.click(screen.getByRole('button', { name: 'toggle' }));
    });
    expect(covers()).toBe(1);
    act(() => {
      fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    });
    expect(covers()).toBe(0);
  });

  it('releases the cover when it unmounts while open', async () => {
    const snowdrop = await bootSnowdrop();
    const view = renderWithSnowdrop(snowdrop, <Harness initial />);
    expect(snowdrop.stores.ui.getState().covers).toBe(1);
    view.unmount();
    expect(snowdrop.stores.ui.getState().covers).toBe(0);
  });
});
