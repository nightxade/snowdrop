import { cleanup, fireEvent } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { JumpToPresent } from './JumpToPresent';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
});

async function pill(count: number, visible = true, onJump = vi.fn()) {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = await bootSnowdrop();
  renderWithSnowdrop(snowdrop, <JumpToPresent visible={visible} count={count} onJump={onJump} />);
  return document.querySelector<HTMLElement>('[data-snowdrop="jump-to-present"]');
}

describe('<JumpToPresent />', () => {
  it('says "Jump to latest" when nothing new arrived below the reader', async () => {
    const button = await pill(0);
    expect(button?.textContent).toBe('Jump to latest');
    expect(button?.hasAttribute('data-new')).toBe(false);
  });

  it('counts what arrived below: singular for one, plural for more, 99+ past ninety-nine', async () => {
    expect((await pill(1))?.textContent).toBe('1 new message');
    cleanup();
    expect((await pill(2))?.textContent).toBe('2 new messages');
    cleanup();
    expect((await pill(99))?.textContent).toBe('99 new messages');
    cleanup();
    const many = await pill(100);
    expect(many?.textContent).toBe('99+ new messages');
    expect(many?.hasAttribute('data-new')).toBe(true);
  });

  it('renders nothing when hidden, and jumps when pressed', async () => {
    expect(await pill(3, false)).toBeNull();
    cleanup();
    const onJump = vi.fn();
    const button = await pill(3, true, onJump);
    fireEvent.click(button!);
    expect(onJump).toHaveBeenCalledTimes(1);
  });
});
