// @vitest-environment node
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { areasOnDisk, globToRegExp, planRun, unknownAreas } from './journeyAreas.mjs';

const table = JSON.parse(
  readFileSync(new URL('../../journeys/areas.json', import.meta.url), 'utf8'),
);
const known = areasOnDisk(new URL('../../journeys', import.meta.url).pathname);

describe('globToRegExp', () => {
  it('lets * stay in a segment and ** cross them', () => {
    expect(globToRegExp('src/*.ts').test('src/a.ts')).toBe(true);
    expect(globToRegExp('src/*.ts').test('src/a/b.ts')).toBe(false);
    expect(globToRegExp('src/**').test('src/a/b/c.ts')).toBe(true);
    expect(globToRegExp('**/*.md').test('README.md')).toBe(true);
    expect(globToRegExp('**/*.md').test('docs/x/y.md')).toBe(true);
    expect(globToRegExp('a.b').test('axb')).toBe(false);
  });
});

describe('journeys/areas.json', () => {
  it('names only areas that have a journey file', () => {
    expect(unknownAreas(table, known)).toEqual([]);
  });

  it('maps a composer source file to the composer journeys and the areas that drive the composer', () => {
    const plan = planRun(['src/ui/features/chat/composer/Composer.tsx'], table);
    expect(plan.all).toBe(false);
    expect(plan.areas).toEqual(expect.arrayContaining(['composer', 'send', 'keyboard', 'vim']));
    expect(plan.areas).not.toContain('sidebar');
    expect(plan.reasons[0].why).toMatch(/composer/u);
  });

  it('maps a journey file to its own area', () => {
    expect(planRun(['journeys/test_composer.py'], table)).toMatchObject({
      all: false,
      areas: ['composer'],
    });
  });

  it('runs everything for a store, a service, a primitive, the shell, the runner and the build inputs', () => {
    for (const file of [
      'src/core/stores/ui.ts',
      'src/core/services/HistoryService.ts',
      'src/core/backend/mock/world.ts',
      'src/ui/primitives/Button.tsx',
      'src/ui/features/shell/AppShell.tsx',
      'src/ui/styles/global.css',
      'src/app/createSnowdrop.ts',
      'src/app/journeyDriver.ts',
      'journeys/harness.py',
      'journeys/areas.json',
      'package.json',
      'vite.config.ts',
    ]) {
      expect(planRun([file], table).all, file).toBe(true);
    }
  });

  it('runs nothing for docs, Rust, Java patches, unit tests and fuzz.py', () => {
    for (const file of [
      'docs/ARCHITECTURE.md',
      'README.md',
      'src-tauri/src/main.rs',
      'patches/signal-cli/0001-a.patch',
      'src/core/stores/ui.test.ts',
      'src/ui/features/chat/composer/Composer.test.tsx',
      'journeys/fuzz.py',
    ]) {
      expect(planRun([file], table), file).toMatchObject({ all: false, areas: [] });
    }
  });

  it('runs everything for a path no rule fits (a new file)', () => {
    const plan = planRun(['src/ui/features/brandNew/Thing.tsx'], table);
    expect(plan.all).toBe(true);
    expect(plan.reasons[0].why).toMatch(/no rule/u);
    expect(planRun(['somewhere/else.bin'], table).all).toBe(true);
  });

  it('takes the union over files, and one shared file makes it everything', () => {
    const two = planRun(
      ['src/ui/features/safety/SafetyNumberDialog.tsx', 'src/ui/features/rail/Rail.tsx'],
      table,
    );
    expect(two.areas).toEqual(expect.arrayContaining(['dialogs', 'sidebar', 'catch_up']));
    const withShared = planRun(
      ['src/ui/features/safety/SafetyNumberDialog.tsx', 'src/core/stores/ui.ts'],
      table,
    );
    expect(withShared.all).toBe(true);
  });

  it('says nothing to run for no changed files', () => {
    expect(planRun([], table)).toMatchObject({ all: false, areas: [] });
  });
});
