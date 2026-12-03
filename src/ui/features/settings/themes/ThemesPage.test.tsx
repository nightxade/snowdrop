/**
 * The import trial: an imported theme applies on probation, and only
 * staying on the page and pressing Keep makes it stick.
 */
import { act, cleanup, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { axe } from 'vitest-axe';
import type { Snowdrop } from '@/app/createSnowdrop';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { ThemesPage } from './ThemesPage';
import { findBar, inBar, queryBar } from './probationQueries';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
});

const THEME = JSON.stringify({
  name: 'Trial',
  id: 'trial',
  tokens: { accent: '#ff0000' },
  css: '.x { color: red; }',
});

async function importTheme(container: HTMLElement) {
  const file = new File([THEME], 'trial.json', { type: 'application/json' });
  // jsdom's File has no text().
  Object.defineProperty(file, 'text', { value: () => Promise.resolve(THEME) });
  const input = container.querySelector<HTMLInputElement>('input[type="file"]')!;
  await act(async () => {
    fireEvent.change(input, { target: { files: [file] } });
    await Promise.resolve();
  });
  return findBar('Keep this theme?');
}

describe('ThemesPage: import trial', () => {
  it('puts a theme with CSS on probation and keeps it on Keep', async () => {
    snowdrop = await bootSnowdrop();
    const before = snowdrop.stores.settings.getState().appearance.themeId;
    const { container, unmount } = renderWithSnowdrop(snowdrop, <ThemesPage />);
    const trial = await importTheme(container);
    expect(snowdrop.stores.settings.getState().appearance.themeId).toBe('trial');
    // The host, not the bar: axe looks into its shadow root, and moves a node that sits outside the page.
    expect(trial.isConnected).toBe(true);
    expect(
      (await axe(document.querySelector<HTMLElement>('[data-probation-host]')!)).violations,
    ).toEqual([]);
    act(() => {
      fireEvent.click(inBar().getByRole('button', { name: 'Keep' }));
    });
    unmount();
    expect(snowdrop.stores.settings.getState().appearance.themeId).toBe('trial');
    expect(before).not.toBe('trial');
  });

  it('puts a token-only theme on probation too, since colours alone can hide the text', async () => {
    snowdrop = await bootSnowdrop();
    const { settings } = snowdrop.stores;
    const before = settings.getState().appearance.themeId;
    const tokensOnly = JSON.stringify({
      name: 'Ghost',
      id: 'ghost',
      tokens: { text: 'transparent' },
    });
    const { container, unmount } = renderWithSnowdrop(snowdrop, <ThemesPage />);
    const file = new File([tokensOnly], 'ghost.json');
    Object.defineProperty(file, 'text', { value: () => Promise.resolve(tokensOnly) });
    await act(async () => {
      fireEvent.change(container.querySelector<HTMLInputElement>('input[type="file"]')!, {
        target: { files: [file] },
      });
      await Promise.resolve();
    });
    await findBar('Keep this theme?');
    expect(settings.getState().appearance.themeId).toBe('ghost');
    unmount();
    expect(settings.getState().appearance.themeId).toBe(before);
    expect(settings.getState().customThemes.some((t) => t.id === 'ghost')).toBe(false);
  });

  it('reverts the trial when the page is left before the user kept it', async () => {
    snowdrop = await bootSnowdrop();
    const { settings } = snowdrop.stores;
    const before = settings.getState().appearance.themeId;
    const { container, unmount } = renderWithSnowdrop(snowdrop, <ThemesPage />);
    await importTheme(container);
    expect(settings.getState().customThemes.some((t) => t.id === 'trial')).toBe(true);

    unmount();

    await waitFor(() => {
      expect(settings.getState().appearance.themeId).toBe(before);
    });
    expect(settings.getState().customThemes.some((t) => t.id === 'trial')).toBe(false);
  });

  it('puts back the theme an import replaced when the page is left mid-trial', async () => {
    snowdrop = await bootSnowdrop();
    const { settings } = snowdrop.stores;
    const original = {
      id: 'trial',
      name: 'Original',
      kind: 'dark' as const,
      tokens: {},
      css: '',
    };
    settings.getState().saveCustomTheme(original);
    const before = settings.getState().appearance.themeId;
    const { container, unmount } = renderWithSnowdrop(snowdrop, <ThemesPage />);
    const file = new File([THEME], 'trial.json');
    Object.defineProperty(file, 'text', { value: () => Promise.resolve(THEME) });
    await act(async () => {
      fireEvent.change(container.querySelector<HTMLInputElement>('input[type="file"]')!, {
        target: { files: [file] },
      });
      await Promise.resolve();
    });
    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: /Replace/u }));
      await Promise.resolve();
    });
    await findBar('Keep this theme?');
    unmount();
    expect(settings.getState().appearance.themeId).toBe(before);
    expect(settings.getState().customThemes.find((t) => t.id === 'trial')?.name).toBe('Original');
  });

  it('keeps a theme the user picked meanwhile when the trial is left, and still removes the import', async () => {
    snowdrop = await bootSnowdrop();
    const { settings } = snowdrop.stores;
    const { container, unmount } = renderWithSnowdrop(snowdrop, <ThemesPage />);
    await importTheme(container);
    act(() => {
      settings.getState().update('appearance', { themeId: 'linen' });
    });
    unmount();
    expect(settings.getState().appearance.themeId).toBe('linen');
    expect(settings.getState().customThemes.some((t) => t.id === 'trial')).toBe(false);
  });

  it('importing the same theme again during its trial still goes back to the first theme, never keeping either', async () => {
    snowdrop = await bootSnowdrop();
    const { settings } = snowdrop.stores;
    const before = settings.getState().appearance.themeId;
    const { container, unmount } = renderWithSnowdrop(snowdrop, <ThemesPage />);
    await importTheme(container);
    const file = new File([THEME], 'trial.json');
    Object.defineProperty(file, 'text', { value: () => Promise.resolve(THEME) });
    await act(async () => {
      fireEvent.change(container.querySelector<HTMLInputElement>('input[type="file"]')!, {
        target: { files: [file] },
      });
      await Promise.resolve();
    });
    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: /Replace/u }));
      await Promise.resolve();
    });
    await findBar('Keep this theme?');
    expect(settings.getState().appearance.themeId).toBe('trial');
    unmount();
    expect(settings.getState().appearance.themeId).toBe(before);
    expect(settings.getState().customThemes.some((t) => t.id === 'trial')).toBe(false);
  });

  it('reverts by itself when the countdown runs out', async () => {
    snowdrop = await bootSnowdrop();
    const { settings } = snowdrop.stores;
    const before = settings.getState().appearance.themeId;
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    try {
      const { container } = renderWithSnowdrop(snowdrop, <ThemesPage />);
      const file = new File([THEME], 'trial.json');
      Object.defineProperty(file, 'text', { value: () => Promise.resolve(THEME) });
      await act(async () => {
        fireEvent.change(container.querySelector<HTMLInputElement>('input[type="file"]')!, {
          target: { files: [file] },
        });
        await vi.advanceTimersByTimeAsync(0);
      });
      expect(queryBar('Keep this theme?')).toBeTruthy();
      for (let i = 0; i < 10; i++)
        await act(async () => {
          await vi.advanceTimersByTimeAsync(1000);
        });
      expect(queryBar('Keep this theme?')).toBeNull();
      expect(settings.getState().appearance.themeId).toBe(before);
      expect(settings.getState().customThemes.some((t) => t.id === 'trial')).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });
});
