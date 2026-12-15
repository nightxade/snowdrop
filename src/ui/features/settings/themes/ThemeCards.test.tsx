/**
 * The theme picker with 23 built-ins: grouped by family (Snowdrop's own first), variants side by side,
 * native radios so the keyboard and screen readers work, and choosing a card applies the theme.
 */
import { act, cleanup, fireEvent, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { axe } from 'vitest-axe';
import type { Snowdrop } from '@/app/createSnowdrop';
import {
  applyAppearance,
  BUILTIN_THEMES,
  clearAppearance,
  findTheme,
  PALETTE_THEMES,
} from '@/core/themes';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { ThemeCards } from './ThemeCards';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  clearAppearance(document);
  await snowdrop?.dispose();
  snowdrop = null;
});

/** A card's radio is named by its theme name followed by its kind ("Rosé Pine Moon" + "Dark"). */
const cardName = (name: string, kind: string) =>
  new RegExp(`^${name}\\s*${kind === 'light' ? 'Light' : 'Dark'}$`, 'u');

const FAMILIES = [
  'Snowdrop',
  'Rosé Pine',
  'Catppuccin',
  'Gruvbox',
  'Nord',
  'Everforest',
  'Tokyo Night',
  'Dracula',
  'Kanagawa',
];

describe('ThemeCards: grouped picker', () => {
  it('shows one labelled group per family, Snowdrop first, variants together', async () => {
    snowdrop = await bootSnowdrop();
    renderWithSnowdrop(snowdrop, <ThemeCards label="Theme" />);

    const picker = screen.getByRole('radiogroup', { name: 'Theme' });
    const groups = within(picker).getAllByRole('group');
    expect(groups.map((g) => within(g).getAllByRole('radio').length)).toEqual([
      4, 3, 4, 2, 1, 2, 3, 1, 3,
    ]);
    for (const [i, family] of FAMILIES.entries())
      expect(screen.getByRole('group', { name: family }), family).toBe(groups[i]);

    const catppuccin = within(screen.getByRole('group', { name: 'Catppuccin' }));
    expect(catppuccin.getAllByRole('radio').map((r) => r.getAttribute('value'))).toEqual([
      'catppuccin-mocha',
      'catppuccin-macchiato',
      'catppuccin-frappe',
      'catppuccin-latte',
    ]);
    expect(catppuccin.getByText('Catppuccin Frappé')).toBeTruthy();
    expect(catppuccin.getByText('Catppuccin Latte').nextSibling?.textContent).toBe('Light');
  });

  it('lists all 23 built-ins as radios in one tab stop group, Dusk selected by default', async () => {
    snowdrop = await bootSnowdrop();
    renderWithSnowdrop(snowdrop, <ThemeCards label="Theme" />);
    const radios = screen.getAllByRole<HTMLInputElement>('radio');
    expect(radios).toHaveLength(BUILTIN_THEMES.length);
    expect(radios.filter((r) => r.checked).map((r) => r.value)).toEqual(['dusk']);
    // One name across the groups: arrow keys walk the whole picker, not just a family.
    expect(new Set(radios.map((r) => r.name)).size).toBe(1);
  });

  it('gives every card an accessible name and has no accessibility violations', async () => {
    snowdrop = await bootSnowdrop();
    const { container } = renderWithSnowdrop(snowdrop, <ThemeCards label="Theme" />);
    for (const theme of BUILTIN_THEMES)
      expect(
        screen.getByRole('radio', { name: cardName(theme.name, theme.kind) }),
        theme.id,
      ).toBeTruthy();
    expect((await axe(container)).violations).toEqual([]);
  });

  it.each(PALETTE_THEMES.map((t) => [t.name, t.id, t.kind] as const))(
    'choosing %s selects it and the engine applies it',
    async (name, id, kind) => {
      snowdrop = await bootSnowdrop();
      renderWithSnowdrop(snowdrop, <ThemeCards label="Theme" />);
      const radio = screen.getByRole<HTMLInputElement>('radio', { name: cardName(name, kind) });
      act(() => {
        fireEvent.click(radio);
      });
      const { appearance } = snowdrop.stores.settings.getState();
      expect(appearance.themeId).toBe(id);
      expect(screen.getByRole<HTMLInputElement>('radio', { checked: true }).value).toBe(id);

      applyAppearance(document, { ...appearance, customCss: '' });
      const theme = findTheme(id);
      expect(document.documentElement.getAttribute('data-theme')).toBe(id);
      expect(document.documentElement.getAttribute('data-theme-kind')).toBe(theme.kind);
      const css = document.getElementById('snowdrop-theme')?.textContent ?? '';
      expect(css).toContain(`--snowdrop-bg-chat: ${theme.tokens['bg-chat']};`);
      expect(css).toContain(`--snowdrop-accent: ${theme.tokens.accent};`);
    },
  );

  it('keeps imported themes in their own group after the built-ins', async () => {
    snowdrop = await bootSnowdrop();
    snowdrop.stores.settings.getState().saveCustomTheme({
      id: 'mine',
      name: 'Mine',
      kind: 'dark',
      tokens: { accent: '#ff0000' },
      css: '',
    });
    renderWithSnowdrop(snowdrop, <ThemeCards label="Theme" />);
    const groups = screen.getAllByRole('group');
    expect(groups.at(-1)).toBe(screen.getByRole('group', { name: 'Imported' }));
    expect(within(groups.at(-1)!).getByRole('radio', { name: /Mine/u })).toBeTruthy();
    expect(groups).toHaveLength(FAMILIES.length + 1);
  });

  it('shows no Imported group when there are no imported themes', async () => {
    snowdrop = await bootSnowdrop();
    renderWithSnowdrop(snowdrop, <ThemeCards label="Theme" />);
    expect(screen.queryByRole('group', { name: 'Imported' })).toBeNull();
  });

  it('deleting an imported theme says so with an Undo that brings it back, as it was', async () => {
    snowdrop = await bootSnowdrop();
    const mine = {
      id: 'mine',
      name: 'Mine',
      kind: 'dark' as const,
      tokens: { accent: '#ff0000' },
      css: '.x { color: red }',
    };
    snowdrop.stores.settings.getState().saveCustomTheme(mine);
    renderWithSnowdrop(snowdrop, <ThemeCards label="Themes" manage />);
    fireEvent.click(screen.getByRole('button', { name: 'Delete Mine' }));
    expect(snowdrop.stores.settings.getState().customThemes).toHaveLength(0);
    const toast = snowdrop.stores.ui.getState().toasts.at(-1);
    expect(toast?.message).toContain('Mine');
    expect(toast?.action?.label).toBe('Undo');
    act(() => {
      toast?.action?.run();
    });
    expect(snowdrop.stores.settings.getState().customThemes).toEqual([mine]);
  });

  it('offers export on every built-in theme in manage mode', async () => {
    snowdrop = await bootSnowdrop();
    const exported: string[] = [];
    renderWithSnowdrop(
      snowdrop,
      <ThemeCards
        label="Themes"
        manage
        onExport={(t) => {
          exported.push(t.id);
        }}
      />,
    );
    expect(screen.getAllByRole('button', { name: /^Export / })).toHaveLength(23);
    fireEvent.click(screen.getByRole('button', { name: 'Export Kanagawa Lotus' }));
    expect(exported).toEqual(['kanagawa-lotus']);
  });
});
