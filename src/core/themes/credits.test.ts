/**
 * Credit for the palettes the built-in colour themes are ported from: the data the About page shows,
 * and THIRD_PARTY_NOTICES.md at the repo root, which must carry every licence line exactly.
 */
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { PALETTE_THEMES } from './palettes';
import { THEME_CREDITS } from './credits';

const notices = readFileSync('THIRD_PARTY_NOTICES.md', 'utf8');

describe('theme credits', () => {
  it('credits every palette family exactly once', () => {
    const families = [...new Set(PALETTE_THEMES.map((t) => t.family))];
    expect(THEME_CREDITS.map((c) => c.family)).toEqual(families);
  });

  it('records the licences as verified upstream', () => {
    const by = Object.fromEntries(THEME_CREDITS.map((c) => [c.family, c]));
    expect(by['Rosé Pine']).toMatchObject({
      licence: 'MIT',
      copyright: 'Copyright (c) 2023 Rosé Pine',
    });
    expect(by.Catppuccin).toMatchObject({
      licence: 'MIT',
      copyright: 'Copyright (c) 2021 Catppuccin',
    });
    expect(by.Gruvbox).toMatchObject({ licence: 'MIT/X11', copyright: null });
    expect(by.Nord?.copyright).toBe(
      'Copyright (c) 2016-present Sven Greb <development@svengreb.de> (https://www.svengreb.de)',
    );
    expect(by.Everforest).toMatchObject({
      licence: 'MIT',
      copyright: 'Copyright (c) 2019 sainnhe',
    });
    expect(by['Tokyo Night']).toMatchObject({ licence: 'Apache-2.0', copyright: null });
    expect(by.Dracula).toMatchObject({
      licence: 'MIT',
      copyright: 'Copyright (c) 2023 Dracula Theme',
    });
    expect(by.Kanagawa).toMatchObject({
      licence: 'MIT',
      copyright: 'Copyright (c) 2021 Tommaso Laurenzi',
    });
  });

  it('gives each credit https links to its palette source and its licence', () => {
    for (const c of THEME_CREDITS) {
      expect(c.sources.length, c.family).toBeGreaterThan(0);
      for (const url of [...c.sources, c.licenceUrl]) expect(url, c.family).toMatch(/^https:\/\//u);
    }
  });
});

describe('THIRD_PARTY_NOTICES.md', () => {
  it.each(THEME_CREDITS.map((c) => [c.family, c] as const))(
    'carries the %s entry in full',
    (_family, c) => {
      expect(notices).toContain(`## ${c.family}`);
      expect(notices).toContain(c.licence);
      if (c.copyright) expect(notices).toContain(c.copyright);
      expect(notices).toContain(c.licenceUrl);
      for (const url of c.sources) expect(notices).toContain(url);
    },
  );

  it('says Gruvbox publishes no copyright line, and what Apache-2.0 asks of Tokyo Night', () => {
    expect(notices).toMatch(/Gruvbox[\s\S]*no copyright line/u);
    expect(notices).toMatch(/Tokyo Night[\s\S]*Apache License, Version 2\.0/u);
    expect(notices).toMatch(/Tokyo Night[\s\S]*Folke Lemaitre/u);
    expect(notices).toMatch(/changes/iu);
  });

  it('includes the MIT permission notice the MIT palettes require', () => {
    expect(notices).toContain('Permission is hereby granted, free of charge');
    expect(notices).toContain('THE SOFTWARE IS PROVIDED "AS IS"');
  });
});
