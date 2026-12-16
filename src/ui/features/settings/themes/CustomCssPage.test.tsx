/**
 * Custom CSS edits preview live but are on probation, like a theme import: they stay only on Keep,
 * go back to the last kept CSS when the countdown runs out or the page is left, and a paste past
 * the size limit is refused.
 */
import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import { MAX_CSS } from '@/core/themes';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { CustomCssPage } from './CustomCssPage';
import { inBar, queryBar } from './probationQueries';

let snowdrop: Snowdrop;
beforeEach(async () => {
  snowdrop = await bootSnowdrop();
  snowdrop.stores.settings.getState().setCustomCss('a { color: green; }');
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
});
afterEach(async () => {
  cleanup();
  vi.useRealTimers();
  await snowdrop.dispose();
});

const css = () => snowdrop.stores.settings.getState().customCss;
const editor = () => screen.getByLabelText<HTMLTextAreaElement>('Custom CSS');
const bar = () => queryBar('Keep these styles?');
// Half a second at a time: the countdown re-arms its timer once React has rendered each tick.
const advance = async (ms: number) => {
  for (let left = ms; left > 0; left -= 500)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(Math.min(500, left));
    });
};
const type = (value: string) => {
  fireEvent.change(editor(), { target: { value } });
};

describe('CustomCssPage: probation', () => {
  it('previews an edit live and puts it on probation', async () => {
    renderWithSnowdrop(snowdrop, <CustomCssPage />);
    expect(bar()).toBeNull();
    type('a { color: red; }');
    await advance(400);
    expect(css()).toBe('a { color: red; }');
    expect(bar()).toBeTruthy();
  });

  it('keeps the edit on Keep, which becomes what a later revert returns to', async () => {
    const { unmount } = renderWithSnowdrop(snowdrop, <CustomCssPage />);
    type('a { color: red; }');
    await advance(400);
    fireEvent.click(inBar().getByRole('button', { name: 'Keep' }));
    expect(bar()).toBeNull();
    await advance(20_000);
    expect(css()).toBe('a { color: red; }');
    type('a { color: blue; }');
    await advance(400);
    fireEvent.click(inBar().getByRole('button', { name: 'Revert' }));
    expect(css()).toBe('a { color: red; }');
    expect(editor().value).toBe('a { color: red; }');
    unmount();
    expect(css()).toBe('a { color: red; }');
  });

  it('Revert goes back to the CSS kept before, in the field and the page', async () => {
    renderWithSnowdrop(snowdrop, <CustomCssPage />);
    type('a { color: red; }');
    await advance(400);
    fireEvent.click(inBar().getByRole('button', { name: 'Revert' }));
    expect(bar()).toBeNull();
    expect(css()).toBe('a { color: green; }');
    expect(editor().value).toBe('a { color: green; }');
  });

  it('reverts with no click when the countdown runs out, and each change restarts it', async () => {
    renderWithSnowdrop(snowdrop, <CustomCssPage />);
    type('a { color: red; }');
    await advance(8000);
    expect(bar()?.textContent).toContain('2s');
    type('a { color: red; top: 0; }');
    await advance(500);
    expect(bar()?.textContent).toContain('10s');
    await advance(9000);
    expect(css()).toBe('a { color: red; top: 0; }');
    await advance(1500);
    expect(bar()).toBeNull();
    expect(css()).toBe('a { color: green; }');
    expect(editor().value).toBe('a { color: green; }');
  });

  it('reverts when the page is left mid-trial, also while the last keystrokes still wait', async () => {
    const { unmount } = renderWithSnowdrop(snowdrop, <CustomCssPage />);
    type('a { color: red; }');
    await advance(400);
    type('a { color: red; top: 0; }');
    unmount();
    await advance(500);
    expect(css()).toBe('a { color: green; }');
  });

  it('puts nothing on probation for empty CSS or a return to the kept CSS', async () => {
    renderWithSnowdrop(snowdrop, <CustomCssPage />);
    type('');
    await advance(400);
    expect(css()).toBe('');
    expect(bar()).toBeNull();
    type('a { color: green; }');
    await advance(400);
    expect(bar()).toBeNull();
  });

  it('refuses a paste past the size limit with a message and keeps what was there', async () => {
    renderWithSnowdrop(snowdrop, <CustomCssPage />);
    type('x'.repeat(MAX_CSS + 1));
    await advance(400);
    expect(css()).toBe('a { color: green; }');
    expect(editor().value).toBe('a { color: green; }');
    expect(bar()).toBeNull();
    expect(screen.getByText(/too large/u)).toBeTruthy();
    type('x'.repeat(MAX_CSS));
    await advance(400);
    expect(css()).toHaveLength(MAX_CSS);
    expect(screen.queryByText(/too large/u)).toBeNull();
  });
});

describe('CustomCssPage: Reset', () => {
  const reset = () => screen.getByRole('button', { name: 'Reset' });

  it('asks first, with Cancel focused, and Cancel keeps the CSS', async () => {
    renderWithSnowdrop(snowdrop, <CustomCssPage />);
    fireEvent.click(reset());
    const dialog = screen.getByRole('alertdialog', { name: 'Clear your custom CSS?' });
    expect(document.activeElement?.textContent).toBe('Cancel');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await advance(500);
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(css()).toBe('a { color: green; }');
    expect(editor().value).toBe('a { color: green; }');
  });

  it('clears the CSS once confirmed, and focus lands in the editor', async () => {
    // The dialog hands focus back on a timer of its own (Radix): let real time run.
    vi.useRealTimers();
    renderWithSnowdrop(snowdrop, <CustomCssPage />);
    fireEvent.click(reset());
    fireEvent.click(
      within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Clear CSS' }),
    );
    await waitFor(() => {
      expect(document.activeElement).toBe(editor());
    });
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(css()).toBe('');
    expect(editor().value).toBe('');
  });
});
