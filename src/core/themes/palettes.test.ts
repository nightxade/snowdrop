/**
 * The 19 built-in themes ported from popular palettes (Rosé Pine, Catppuccin, Gruvbox, Nord,
 * Everforest, Tokyo Night, Dracula, Kanagawa): their shape, readability and provenance.
 * Contrast of the shared tokens is also covered for every built-in by src/test/contrast.test.ts.
 */
import { describe, expect, it } from 'vitest';
import { BUILTIN_THEMES, DUSK, findTheme, groupThemesByFamily, type Theme } from './builtin';
import { compositeOver, contrastRatio, parseHex, relativeLuminance } from './color';
import { textSurfaces } from './engine';
import { PALETTE_META, PALETTE_THEMES } from './palettes';
import { isTokenName, type TokenName } from './tokens';
import { isValidTokenValue } from './tokenValues';

const IDS = [
  'rose-pine',
  'rose-pine-moon',
  'rose-pine-dawn',
  'catppuccin-mocha',
  'catppuccin-macchiato',
  'catppuccin-frappe',
  'catppuccin-latte',
  'gruvbox-dark',
  'gruvbox-light',
  'nord',
  'everforest-dark',
  'everforest-light',
  'tokyo-night',
  'tokyo-night-storm',
  'tokyo-night-day',
  'dracula',
  'kanagawa-wave',
  'kanagawa-dragon',
  'kanagawa-lotus',
] as const;

const LIGHT = new Set([
  'rose-pine-dawn',
  'catppuccin-latte',
  'gruvbox-light',
  'everforest-light',
  'tokyo-night-day',
  'kanagawa-lotus',
]);

const REQUIRED: TokenName[] = [
  'bg-rail',
  'bg-sidebar',
  'bg-chat',
  'bg-elevated',
  'bg-floating',
  'bg-input',
  'bg-hover',
  'bg-active',
  'bg-selected',
  'bg-overlay',
  'border',
  'border-strong',
  'text',
  'text-strong',
  'text-muted',
  'text-faint',
  'text-on-accent',
  'text-on-avatar',
  'text-on-danger',
  'text-link',
  'accent',
  'accent-hover',
  'accent-active',
  'accent-soft',
  'danger',
  'danger-strong',
  'danger-soft',
  'success',
  'warning',
  'info',
  'mention-bg',
  'mention-bar',
  'mention-pill-bg',
  'mention-pill-text',
  'code-bg',
  'spoiler-bg',
  'highlight-bg',
  'focus-ring',
  'scrollbar-thumb',
  ...Array.from({ length: 12 }, (_, i) => `avatar-${i + 1}` as TokenName),
];

const HEX = /^#[0-9a-f]{6}$/u;
const hexTokens = (theme: Theme) =>
  (Object.entries(theme.tokens) as [TokenName, string][]).filter(([, v]) => HEX.test(v));

describe('palette themes: the set', () => {
  it('has the 19 requested themes, after Snowdrop’s own four, in family order', () => {
    expect(PALETTE_THEMES.map((t) => t.id)).toEqual([...IDS]);
    expect(BUILTIN_THEMES.map((t) => t.id)).toEqual([
      'dusk',
      'midnight',
      'linen',
      'high-contrast',
      ...IDS,
    ]);
    expect(new Set(BUILTIN_THEMES.map((t) => t.id)).size).toBe(23);
    expect(new Set(BUILTIN_THEMES.map((t) => t.name)).size).toBe(23);
  });

  it('keeps Dusk the default and still resolves every new id', () => {
    expect(findTheme('missing')).toBe(DUSK);
    for (const id of IDS) expect(findTheme(id).id).toBe(id);
  });

  it('groups by family: Snowdrop first, then each palette, variants together', () => {
    const groups = groupThemesByFamily(BUILTIN_THEMES);
    expect(groups.map((g) => [g.family, g.themes.map((t) => t.name)])).toEqual([
      ['Snowdrop', ['Dusk', 'Midnight', 'Linen', 'High Contrast']],
      ['Rosé Pine', ['Rosé Pine', 'Rosé Pine Moon', 'Rosé Pine Dawn']],
      [
        'Catppuccin',
        ['Catppuccin Mocha', 'Catppuccin Macchiato', 'Catppuccin Frappé', 'Catppuccin Latte'],
      ],
      ['Gruvbox', ['Gruvbox Dark', 'Gruvbox Light']],
      ['Nord', ['Nord']],
      ['Everforest', ['Everforest Dark', 'Everforest Light']],
      ['Tokyo Night', ['Tokyo Night', 'Tokyo Night Storm', 'Tokyo Night Day']],
      ['Dracula', ['Dracula']],
      ['Kanagawa', ['Kanagawa Wave', 'Kanagawa Dragon', 'Kanagawa Lotus']],
    ]);
  });

  it('groups themes without a family under Snowdrop, keeping the order given', () => {
    const loose: Theme = { ...DUSK, id: 'loose', name: 'Loose', family: undefined };
    expect(groupThemesByFamily([loose]).map((g) => g.family)).toEqual(['Snowdrop']);
  });
});

describe.each(PALETTE_THEMES.map((t) => [t.name, t] as const))('%s', (_name, theme) => {
  const meta = PALETTE_META[theme.id]!;

  it('has an id, a one-line description and the right kind', () => {
    expect(theme.id).toMatch(/^[a-z0-9][a-z0-9-]*$/u);
    expect(theme.description.length).toBeGreaterThan(10);
    expect(theme.description).not.toContain('\n');
    expect(theme.kind).toBe(LIGHT.has(theme.id) ? 'light' : 'dark');
  });

  it('sets only known tokens, with valid values, and every token a theme needs', () => {
    for (const [name, value] of Object.entries(theme.tokens)) {
      expect(isTokenName(name), name).toBe(true);
      expect(isValidTokenValue(name as TokenName, value, null), `${name}: ${value}`).toBe(true);
    }
    for (const name of REQUIRED) expect(theme.tokens[name], name).toBeTruthy();
  });

  it('has 12 distinct-enough avatar hues and a preview taken from its own tokens', () => {
    const avatars = Array.from(
      { length: 12 },
      (_, i) => theme.tokens[`avatar-${i + 1}` as TokenName],
    );
    expect(new Set(avatars).size).toBeGreaterThanOrEqual(11);
    expect(theme.preview).toEqual([
      theme.tokens['bg-rail'],
      theme.tokens['bg-chat'],
      theme.tokens.text,
      theme.tokens.accent,
    ]);
  });

  it('orders surfaces the way the kind implies (dark: rail darkest; light: rail darkest too)', () => {
    const lum = (name: TokenName) => relativeLuminance(parseHex(theme.tokens[name]!)!);
    expect(lum('bg-rail')).toBeLessThanOrEqual(lum('bg-sidebar') + 1e-9);
    expect(lum('bg-sidebar')).toBeLessThanOrEqual(lum('bg-chat') + 1e-9);
    expect(lum('bg-chat')).toBeLessThanOrEqual(lum('bg-elevated') + 1e-9);
    expect(lum('bg-rail')).toBeLessThan(lum('bg-chat'));
    // The kind agrees with the chat background (a dark theme has a dark chat).
    expect(lum('bg-chat') > 0.3).toBe(theme.kind === 'light');
  });

  // Provenance: every opaque colour is either one of the palette's own, derived (listed), or
  // contrast-adjusted (listed with before and after).
  it('uses only palette colours, listed derivations and recorded contrast adjustments', () => {
    const adjusted = new Set(meta.adjusted.map((a) => a.token));
    const derived = new Set<string>(meta.derived);
    const palette = new Set(meta.palette.map((c) => c.toLowerCase()));
    for (const [name, value] of hexTokens(theme)) {
      if (adjusted.has(name) || derived.has(name)) continue;
      expect(palette.has(value), `${name} ${value} is not in the ${theme.name} palette`).toBe(true);
    }
    for (const a of meta.adjusted) {
      expect(theme.tokens[a.token], a.token).toBe(a.to);
      expect(a.from.toLowerCase()).not.toBe(a.to);
      expect(contrastRatio(a.to, a.against), `${a.token} adjusted`).toBeGreaterThanOrEqual(4.5);
    }
    for (const name of derived) expect(isTokenName(name), name).toBe(true);
  });

  it('takes the signature colours straight from the palette, never from a derivation', () => {
    const derived = new Set<string>(meta.derived);
    for (const name of [
      'bg-chat',
      'text',
      'accent',
      'danger',
      'success',
      'warning',
      'info',
      'mention-bar',
      'focus-ring',
    ])
      expect(derived.has(name), name).toBe(false);
  });

  const surfaces = [
    ...new Set(
      [
        ...([
          'bg-rail',
          'bg-sidebar',
          'bg-chat',
          'bg-elevated',
          'bg-floating',
          'bg-input',
        ] as const),
      ].map((n) => theme.tokens[n]!),
    ),
    ...textSurfaces(theme),
  ];

  it.each(['text', 'text-strong', 'text-muted', 'text-faint', 'text-link'] as TokenName[])(
    '%s ≥ 4.5 on every surface, hover and selected tint',
    (fg) => {
      for (const bg of surfaces)
        expect(contrastRatio(theme.tokens[fg]!, bg), `${fg} on ${bg}`).toBeGreaterThanOrEqual(4.5);
    },
  );

  it.each(['danger', 'warning', 'success', 'info'] as TokenName[])(
    'status colour %s ≥ 4.5 as text on every surface',
    (fg) => {
      for (const bg of surfaces)
        expect(contrastRatio(theme.tokens[fg]!, bg), `${fg} on ${bg}`).toBeGreaterThanOrEqual(4.5);
    },
  );

  it('text on accent, danger and every avatar hue ≥ 4.5', () => {
    const t = theme.tokens;
    expect(contrastRatio(t['text-on-accent']!, t.accent!)).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(t['text-on-danger']!, t['danger-strong']!)).toBeGreaterThanOrEqual(4.5);
    for (let i = 1; i <= 12; i++)
      expect(
        contrastRatio(t['text-on-avatar']!, t[`avatar-${i}` as TokenName]!),
        `avatar-${i}`,
      ).toBeGreaterThanOrEqual(4.5);
  });

  it('accent stands out from the chat surface and from the text colour of mentions', () => {
    const t = theme.tokens;
    expect(contrastRatio(t.accent!, t['bg-chat']!)).toBeGreaterThanOrEqual(1.5);
    const pill = compositeOver(t['mention-pill-bg']!, t['bg-chat']!)!;
    expect(contrastRatio(t['mention-pill-text']!, pill)).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(t.text!, t['code-bg']!)).toBeGreaterThanOrEqual(4.5);
  });

  it('spoiler blocks differ from the chat surface they sit on', () => {
    expect(contrastRatio(theme.tokens['spoiler-bg']!, theme.tokens['bg-chat']!)).toBeGreaterThan(
      1.15,
    );
  });
});
