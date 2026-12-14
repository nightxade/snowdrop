/**
 * Themes the pre-unlock screens from the plaintext boot mirror
 * (APPEARANCE_BOOT_KEY) before any vault is open. Exercised against the real
 * jsdom `document` (as themes.test.ts does for applyAppearance) and the real
 * `localStorage` defaultStorage() reads from.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { APPEARANCE_BOOT_KEY } from '@/core/persistence';
import { clearAppearance, exportTheme, STYLE_IDS } from '@/core/themes';
import { applyBootAppearance, applyConfigBootAppearance } from './bootAppearance';
import { createMemoryConfigTier } from './configTier/memoryPort';

afterEach(() => {
  localStorage.removeItem(APPEARANCE_BOOT_KEY);
  clearAppearance(document);
});

describe('applyBootAppearance', () => {
  it('applies the default (standard) shell when nothing was ever mirrored', () => {
    applyBootAppearance(document);
    expect(document.documentElement.hasAttribute('data-shell')).toBe(false);
    expect(document.documentElement.getAttribute('data-theme')).toBe('dusk');
  });

  it('applies a mirrored TUI shell choice, with no flash of the standard one', () => {
    localStorage.setItem(
      APPEARANCE_BOOT_KEY,
      JSON.stringify({ themeId: 'linen', density: 'compact', shell: 'tui' }),
    );
    applyBootAppearance(document);
    expect(document.documentElement.getAttribute('data-shell')).toBe('tui');
    expect(document.documentElement.getAttribute('data-theme')).toBe('linen');
    // A mirror written before density was removed still reads; the key is ignored.
    expect(document.documentElement.hasAttribute('data-density')).toBe(false);
  });

  it('falls back to standard for a malformed or unknown shell value', () => {
    localStorage.setItem(
      APPEARANCE_BOOT_KEY,
      JSON.stringify({ themeId: 'dusk', density: 'comfortable', shell: 'retro' }),
    );
    applyBootAppearance(document);
    expect(document.documentElement.hasAttribute('data-shell')).toBe(false);

    localStorage.setItem(APPEARANCE_BOOT_KEY, 'not json');
    applyBootAppearance(document);
    expect(document.documentElement.hasAttribute('data-shell')).toBe(false);
  });
});

/** The config tier is plain files, readable before the vault is unlocked. */
describe('applyConfigBootAppearance', () => {
  const theme = exportTheme({
    id: 'wallbash',
    name: 'Wallbash',
    kind: 'light',
    tokens: { 'bg-chat': '#fafafa', text: '#101010', accent: '#336699' },
    css: '',
  });

  it('paints the unlock screen from config.json, its theme file and custom.css', async () => {
    const port = createMemoryConfigTier({
      'config.json': JSON.stringify({
        appearance: { themeId: 'wallbash', density: 'compact', accent: '#ff0066' },
      }),
      'themes/wallbash.json': theme,
      'custom.css': '.marker { color: red; }',
    });
    await applyConfigBootAppearance(document, port);
    const root = document.documentElement;
    expect(root.getAttribute('data-theme')).toBe('wallbash');
    expect(root.getAttribute('data-theme-kind')).toBe('light');
    expect(root.hasAttribute('data-density')).toBe(false);
    expect(document.getElementById(STYLE_IDS.theme)?.textContent).toContain('#ff0066');
    expect(document.getElementById(STYLE_IDS.customCss)?.textContent).toContain('.marker');
  });

  it('uses Dusk when the named theme file is missing', async () => {
    const port = createMemoryConfigTier({
      'config.json': JSON.stringify({ appearance: { themeId: 'wallbash' } }),
    });
    await applyConfigBootAppearance(document, port);
    expect(document.documentElement.getAttribute('data-theme')).toBe('dusk');
  });

  it('leaves the mirror’s appearance alone when there is no config.json yet', async () => {
    localStorage.setItem(
      APPEARANCE_BOOT_KEY,
      JSON.stringify({ themeId: 'linen', density: 'compact', shell: 'standard' }),
    );
    applyBootAppearance(document);
    await applyConfigBootAppearance(document, createMemoryConfigTier());
    expect(document.documentElement.getAttribute('data-theme')).toBe('linen');
  });

  it('leaves it alone for a bad config.json, and when the files cannot be read', async () => {
    applyBootAppearance(document);
    await applyConfigBootAppearance(
      document,
      createMemoryConfigTier({ 'config.json': '{ broken' }),
    );
    expect(document.documentElement.getAttribute('data-theme')).toBe('dusk');
    const failing = createMemoryConfigTier();
    failing.read = () => Promise.reject(new Error('no folder'));
    await expect(applyConfigBootAppearance(document, failing)).resolves.toBeUndefined();
  });
});
