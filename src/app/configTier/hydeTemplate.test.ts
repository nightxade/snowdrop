/**
 * The HyDE wallbash template (docs/integrations/hyde/snowdrop.dcol): rendered with a sample
 * palette, the way wallbash substitutes its `<wallbash_*>` placeholders, then fed through the real
 * theme import validation and the engine's contrast handling.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { defaultSettings } from '@/core/stores';
import {
  buildThemeCss,
  contrastRatio,
  ENGINE_TOKENS,
  parseThemeJson,
  textSurfaces,
  toTheme,
} from '@/core/themes';
import palettes from './fixtures/wallbash-palettes.json';

type Palette = Record<string, string>;

const TEMPLATE = readFileSync(
  path.resolve(process.cwd(), 'docs/integrations/hyde/snowdrop.dcol'),
  'utf8',
);

/** What wallbash does: swaps each `<wallbash_name>` for the palette's value. */
function render(template: string, palette: Palette): { target: string; body: string } {
  const substituted = template.replace(/<wallbash_([a-z0-9_]+)>/giu, (whole, name: string) => {
    const value = palette[name];
    if (value === undefined) throw new Error(`the palette has no ${whole}`);
    return value;
  });
  const [target, ...rest] = substituted.split('\n');
  return { target: target ?? '', body: rest.join('\n') };
}

function importRendered(palette: Palette) {
  const { target, body } = render(TEMPLATE, palette);
  const result = parseThemeJson(body);
  if (!result.ok)
    throw new Error(`the rendered template does not import: ${result.errors.join(' ')}`);
  return { target, body, theme: result.theme, warnings: result.warnings };
}

const accentTextOf = (css: string): string =>
  /--snowdrop-accent-text:\s*([^;]+);/u.exec(css)?.[1]?.trim() ?? '';

function engineCss(theme: ReturnType<typeof importRendered>['theme']): string {
  const a = defaultSettings().appearance;
  return buildThemeCss({
    ...a,
    themeId: theme.id,
    accent: null,
    customCss: '',
    extraThemes: [toTheme(theme)],
  });
}

describe('the wallbash template for Snowdrop', () => {
  it('targets themes/wallbash.json in the config folder, with no script', () => {
    const first = TEMPLATE.split('\n')[0];
    expect(first).toBe('${XDG_CONFIG_HOME}/snowdrop/themes/wallbash.json');
    expect(first).not.toContain('|');
  });

  it('uses only placeholders wallbash fills in', () => {
    const names = [...TEMPLATE.matchAll(/<wallbash_([a-z0-9_]+)>/giu)].map((m) => m[1]);
    expect(names.length).toBeGreaterThan(10);
    for (const name of names)
      expect(name, name).toMatch(/^(mode|pry[1-4]|txt[1-4]|[1-4]xa[1-9])$/u);
  });

  it.each(['dark', 'light'] as const)('renders into a theme the import accepts (%s)', (mode) => {
    const { theme, warnings, body } = importRendered(palettes[mode]);
    expect(body).not.toContain('<wallbash_');
    expect(theme.id).toBe('wallbash');
    expect(theme.name).toBe('Wallbash');
    expect(warnings, 'no token the engine sets itself, no CSS removed').toEqual([]);
    expect(Object.keys(theme.tokens).length).toBeGreaterThan(15);
  });

  it('makes kind follow wallbash’s mode', () => {
    expect(importRendered(palettes.dark).theme.kind).toBe('dark');
    expect(importRendered(palettes.light).theme.kind).toBe('light');
  });

  it('never sets an engine token', () => {
    const { target: _target, body } = render(TEMPLATE, palettes.dark);
    const tokens = Object.keys((JSON.parse(body) as { tokens: object }).tokens);
    for (const engine of ENGINE_TOKENS) expect(tokens).not.toContain(engine);
  });

  it('keeps the text readable on its surfaces for the sample palettes', () => {
    for (const mode of ['dark', 'light'] as const) {
      const { theme } = importRendered(palettes[mode]);
      const surfaces = textSurfaces(toTheme(theme));
      const text = theme.tokens.text as string;
      for (const surface of surfaces)
        expect(contrastRatio(text, surface), `${mode}: text on ${surface}`).toBeGreaterThanOrEqual(
          4.5,
        );
    }
  });

  it('leaves a well-contrasted accent as it is', () => {
    const { theme } = importRendered(palettes.dark);
    expect(accentTextOf(engineCss(theme)).toLowerCase()).toBe(
      (theme.tokens.accent ?? '').toLowerCase(),
    );
  });

  it('has the engine fix the accent text of a deliberately low-contrast palette, and only that', () => {
    const { theme } = importRendered(palettes.lowContrast);
    const css = engineCss(theme);
    const surfaces = textSurfaces(toTheme(theme));
    const accent = theme.tokens.accent as string;
    const fixed = accentTextOf(css);

    // The accent itself fails on the surfaces text sits on...
    expect(Math.min(...surfaces.map((s) => contrastRatio(accent, s)))).toBeLessThan(4.5);
    // ...so the engine derives a different, readable accent-text,
    expect(fixed.toLowerCase()).not.toBe(accent.toLowerCase());
    for (const surface of surfaces)
      expect(contrastRatio(fixed, surface), `accent text on ${surface}`).toBeGreaterThanOrEqual(
        4.5,
      );
    // and the token it fixes is the one the template does not (and may not) set.
    const touched = ['accent-text'].filter((name) => !(name in theme.tokens));
    expect(touched).toEqual(['accent-text']);
    expect(ENGINE_TOKENS).toContain('accent-text');
  });
});
