/** Typing in the Settings search: below 760 px the field stays (and keeps focus); Esc clears before it closes. */
import { cleanup, fireEvent, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import { bootSnowdrop, renderWithSnowdrop, settle } from '@/test/renderWithSnowdrop';
import { SettingsOverlay } from './SettingsOverlay';

vi.mock('./SettingsPage', () => ({
  SettingsPage: ({ id }: { id: string }) => <p>page {id}</p>,
}));

const live: Snowdrop[] = [];
afterEach(async () => {
  cleanup();
  vi.unstubAllGlobals();
  for (const s of live.splice(0)) await s.dispose();
});

function narrow(on: boolean) {
  vi.stubGlobal('matchMedia', () => ({
    matches: on,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }));
}

async function open(onClose = vi.fn()) {
  const snowdrop = await bootSnowdrop();
  live.push(snowdrop);
  renderWithSnowdrop(snowdrop, <SettingsOverlay onClose={onClose} />);
  await settle(snowdrop);
  return { onClose, field: screen.getByRole<HTMLInputElement>('searchbox') };
}

const view = () => document.querySelector('[data-snowdrop="settings"]')?.getAttribute('data-view');

describe('Settings search in a narrow window', () => {
  it('keeps the field and its focus, with the results as the screen below it', async () => {
    narrow(true);
    const { field } = await open();
    expect(view()).toBe('nav');
    field.focus();
    fireEvent.change(field, { target: { value: 'theme' } });
    // Not the page screen (which hides the nav and with it the field).
    expect(view()).toBe('results');
    expect(document.activeElement).toBe(field);
    expect(field.value).toBe('theme');
    expect(screen.getByText(/Results for/u)).toBeTruthy();
    fireEvent.change(field, { target: { value: '' } });
    expect(view()).toBe('nav');
  });

  it('leaves a wide window as it was', async () => {
    narrow(false);
    const { field } = await open();
    fireEvent.change(field, { target: { value: 'theme' } });
    expect(view()).toBe('both');
  });
});

describe('Esc in the Settings search', () => {
  it('clears a field with text first; the next Esc closes Settings', async () => {
    narrow(false);
    const { onClose, field } = await open();
    field.focus();
    fireEvent.change(field, { target: { value: 'theme' } });
    fireEvent.keyDown(field, { key: 'Escape' });
    expect(field.value).toBe('');
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.keyDown(field, { key: 'Escape' });
    expect(onClose).toHaveBeenCalled();
  });
});
