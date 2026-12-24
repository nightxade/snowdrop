import { act, cleanup, fireEvent, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { DesktopAdmin } from '@/core/backend';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { AppearancePage } from './AppearancePage';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
});

const appearance = () => snowdrop!.stores.settings.getState().appearance;

async function render(patch: Partial<ReturnType<typeof appearance>> = {}) {
  snowdrop = await bootSnowdrop();
  snowdrop.stores.settings.getState().update('appearance', patch);
  renderWithSnowdrop(snowdrop, <AppearancePage />);
}

const optionLabels = (select: HTMLElement) =>
  within(select)
    .getAllByRole('option')
    .map((o) => o.textContent);

describe('Settings → Appearance: Zoom', () => {
  it('is a dropdown of the zoom steps, at 100% by default, not a slider that moves under the pointer', async () => {
    await render();
    expect(screen.queryAllByRole('slider')).toHaveLength(0);
    const zoom = screen.getByRole<HTMLSelectElement>('combobox', { name: 'Zoom' });
    expect(optionLabels(zoom)).toEqual([
      '67%',
      '75%',
      '80%',
      '90%',
      '100%',
      '110%',
      '125%',
      '150%',
      '175%',
      '200%',
    ]);
    expect(zoom.selectedOptions[0]?.textContent).toBe('100%');
  });

  it('sets the zoom to the chosen step', async () => {
    await render();
    act(() => {
      fireEvent.change(screen.getByRole('combobox', { name: 'Zoom' }), {
        target: { value: '1.25' },
      });
    });
    expect(appearance().zoom).toBe(1.25);
  });

  it('shows a stored zoom between two steps as the nearest step and leaves it as stored', async () => {
    await render({ zoom: 1.2 });
    const zoom = screen.getByRole<HTMLSelectElement>('combobox', { name: 'Zoom' });
    expect(zoom.selectedOptions[0]?.textContent).toBe('125%');
    expect(appearance().zoom).toBe(1.2);
  });
});

describe('Settings → Appearance: Font size', () => {
  it('is a dropdown of 12, 13, 14, 15, 16, 17, 18, 20 and 24 px, at 15 by default', async () => {
    await render();
    const size = screen.getByRole<HTMLSelectElement>('combobox', { name: 'Font size' });
    expect(optionLabels(size)).toEqual([
      '12 px',
      '13 px',
      '14 px',
      '15 px',
      '16 px',
      '17 px',
      '18 px',
      '20 px',
      '24 px',
    ]);
    expect(size.selectedOptions[0]?.textContent).toBe('15 px');
  });

  it('sets the size, and shows a stored size that is not listed as the nearest one', async () => {
    await render({ fontSize: 22 });
    const size = screen.getByRole<HTMLSelectElement>('combobox', { name: 'Font size' });
    expect(size.selectedOptions[0]?.textContent).toBe('20 px');
    expect(appearance().fontSize).toBe(22);
    act(() => {
      fireEvent.change(size, { target: { value: '24' } });
    });
    expect(appearance().fontSize).toBe(24);
  });
});

describe('Settings → Appearance: Theme', () => {
  const header = () => screen.getByRole('button', { name: /^Theme/u });
  const cards = () => document.querySelectorAll('[data-theme-card]');

  it('is collapsed by default, showing the current theme in its header', async () => {
    await render();
    expect(header().getAttribute('aria-expanded')).toBe('false');
    expect(header().textContent).toContain('Dusk');
    expect(cards()).toHaveLength(0);
    expect(header().querySelector('[data-theme-swatch]')).not.toBeNull();
  });

  it('opens to the theme cards and closes again, remembering it in the view state, not a setting', async () => {
    await render();
    const before = JSON.stringify(snowdrop!.stores.settings.getState().appearance);
    act(() => {
      fireEvent.click(header());
    });
    expect(header().getAttribute('aria-expanded')).toBe('true');
    expect(cards().length).toBeGreaterThan(10);
    expect(snowdrop!.stores.ui.getState().themesOpen).toBe(true);
    expect(JSON.stringify(appearance())).toBe(before);
    act(() => {
      fireEvent.click(header());
    });
    expect(cards()).toHaveLength(0);
    expect(snowdrop!.stores.ui.getState().themesOpen).toBe(false);
  });

  it('names the picked theme in the header after choosing one', async () => {
    await render();
    act(() => {
      fireEvent.click(header());
    });
    act(() => {
      fireEvent.click(screen.getByRole('radio', { name: /Linen/u }));
    });
    expect(appearance().themeId).toBe('linen');
    expect(header().textContent).toContain('Linen');
  });

  it('stays open when the page is shown again', async () => {
    await render();
    snowdrop!.stores.ui.getState().setThemesOpen(true);
    cleanup();
    renderWithSnowdrop(snowdrop!, <AppearancePage />);
    expect(header().getAttribute('aria-expanded')).toBe('true');
  });
});

describe('Settings → Appearance: colours from the wallpaper', () => {
  const link = () => screen.queryByRole('link', { name: /follow your wallpaper/u });

  it('points to the guide on the desktop, without opening the themes', async () => {
    snowdrop = await bootSnowdrop();
    renderWithSnowdrop({ ...snowdrop, desktop: {} as DesktopAdmin }, <AppearancePage />);
    expect(link()?.getAttribute('href')).toBe(
      'https://github.com/nightxade/snowdrop/blob/main/docs/THEMING.md#match-your-wallpaper',
    );
    expect(link()?.getAttribute('target')).toBe('_blank');
  });

  it('is not offered in the browser, which has no themes folder', async () => {
    await render();
    expect(link()).toBeNull();
  });
});
