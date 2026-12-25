/**
 * The pywal template (docs/integrations/pywal/snowdrop.json): filled in the way pywal does (Python's
 * string formatting), then fed through the real theme import validation.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { contrastRatio, ENGINE_TOKENS, parseThemeJson, textSurfaces, toTheme } from '@/core/themes';

const TEMPLATE = readFileSync(
  path.resolve(process.cwd(), 'docs/integrations/pywal/snowdrop.json'),
  'utf8',
);

/** Two of pywal's own colour schemes (gruvbox hard, and solarized light). */
const PALETTES = {
  dark: { background: '#1d2021', foreground: '#d5c4a1', color4: '#83a598' },
  light: { background: '#fdf6e3', foreground: '#586e75', color4: '#268bd2' },
};

function render(palette: Record<string, string>): string {
  return TEMPLATE.replace(/\{\{|\}\}|\{([a-z0-9]+)\}/gu, (whole, name: string | undefined) => {
    if (name === undefined) return whole.charAt(0);
    const value = palette[name];
    if (value === undefined) throw new Error(`pywal has no ${whole}`);
    return value;
  });
}

describe('the pywal template for Snowdrop', () => {
  it.each(['dark', 'light'] as const)('renders into a theme the import accepts (%s)', (mode) => {
    const result = parseThemeJson(render(PALETTES[mode]));
    if (!result.ok) throw new Error(result.errors.join(' '));
    expect(result.warnings).toEqual([]);
    expect(result.theme.id).toBe('pywal');
    expect(result.theme.name).toBe('Pywal');
    for (const token of Object.keys(result.theme.tokens))
      expect(ENGINE_TOKENS).not.toContain(token);
  });

  it('keeps the text readable on the dark sample’s surfaces', () => {
    const result = parseThemeJson(render(PALETTES.dark));
    if (!result.ok) throw new Error(result.errors.join(' '));
    for (const surface of textSurfaces(toTheme(result.theme)))
      expect(contrastRatio(PALETTES.dark.foreground, surface), surface).toBeGreaterThanOrEqual(4.5);
  });
});
