import { test } from 'vitest';
import { parseConfigJson, serializeConfigJson } from '@/app/configTier/configFile';
import { golden } from './golden';

const j = (value: unknown) => JSON.stringify(value);

const FILES: string[] = [
  '{}',
  '[1]',
  '{nope',
  'null',
  '',
  j({ version: 1 }),
  j({ version: 2, appearance: { zoom: 1.2 } }),
  j({ version: 1.5, appearance: null }),
  j({ version: 'two', appearance: [] }),
  j({ appearance: { accent: '#112233', futureKnob: 7 }, somethingNew: { a: [1, 0.5, null] } }),
  j({ appearance: { fontScale: 1.2, density: 'compact', zoom: 1.2 } }),
  j({ appearance: { showAvatarsInCompact: false } }),
  j({ appearance: { showAvatarsInCompact: true, showAvatars: false } }),
  j({ behaviour: { fontScale: 1 }, notifications: { density: 2, later: 'x' } }),
  j({ connection: { account: '+15551234567' }, customCss: 'a{}', customThemes: [] }),
  j({
    appearance: { accent: 'red', fontSize: 99, themeId: 'Not A Slug', zoom: 'big', saturation: -1 },
    notifications: { mode: 'sometimes', sound: false },
    behaviour: { markdown: 'yes', enterToSend: false },
  }),
  j({
    keybinds: { 'core.createSpace': 'Mod+Shift+N', bad: 4, unbound: '', 'no spaces': 'A', é: 'B' },
    plugins: {
      'vim-mode': { enabled: true },
      'clear-urls': { enabled: 'yes' },
      'Bad Id!': { enabled: true },
      '.hidden': { enabled: true },
      'a.b_c-1': { enabled: false, settings: { secret: 'x' } },
      none: null,
    },
  }),
  j({ keybinds: { long: 'x'.repeat(65), fits: 'x'.repeat(64), wide: '😀'.repeat(33) } }),
  j({ keybinds: { ['k'.repeat(100)]: 'a', ['k'.repeat(101)]: 'b' } }),
  j({ plugins: { ['p'.repeat(64)]: { enabled: true }, ['p'.repeat(65)]: { enabled: true } } }),
  j({ plugins: [], keybinds: 'x' }),
  '{"keybinds":{"constructor":"A","toString":"C"},"plugins":{"constructor":{"enabled":true}}}',
  j({ appearance: { reducedMotion: 'on', shell: 'tui', clock24h: true, fontSize: 17.4 } }),
  j({ zeta: 1, version: 1, alpha: 'é\n"', appearance: { zzz: {}, aaa: [] } }),
];

test('config.json', () => {
  golden('core', 'config_file', FILES, (text) => {
    try {
      const { data, extra, notes } = parseConfigJson(text);
      return { notes, written: serializeConfigJson(data, extra) };
    } catch {
      return null;
    }
  });
});
