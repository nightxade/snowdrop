import { describe, expect, it } from 'vitest';
import { ManualScheduler } from '@/core/lib';
import {
  createSettingsStore,
  defaultSettings,
  splitSettings,
  type SettingsStore,
} from '@/core/stores';
import { exportTheme } from '@/core/themes';
import { ConfigSync, SETTLE_MS } from './ConfigSync';
import { NO_EXTRA, serializeConfigJson } from './configFile';
import { createMemoryConfigTier, type MemoryConfigTier } from './memoryPort';

const theme = (id: string, accent = '#aa3300') =>
  exportTheme({
    id,
    name: id,
    kind: 'dark',
    tokens: { accent, 'bg-chat': '#101010', text: '#f0f0f0' },
    css: '',
  });

const configWith = (
  patch: { appearance?: Record<string, unknown> } & Record<string, unknown> = {},
) => JSON.stringify({ version: 1, ...patch, appearance: { ...patch.appearance } });

interface Rig {
  port: MemoryConfigTier;
  store: SettingsStore;
  sched: ManualScheduler;
  sync: ConfigSync;
  notices: string[];
}

async function rig(files: Record<string, string> = {}): Promise<Rig> {
  const port = createMemoryConfigTier(files);
  const store = createSettingsStore(defaultSettings());
  const sched = new ManualScheduler();
  const notices: string[] = [];
  const sync = new ConfigSync({
    settings: store,
    port,
    scheduler: sched,
    notify: (m) => notices.push(m),
  });
  sync.applyInitial(await port.read());
  await sync.start();
  return { port, store, sched, sync, notices };
}

/** Lets the promises a write chain through settle. */
const settle = async (sched: ManualScheduler, ms = 200) => {
  sched.advance(ms);
  for (let i = 0; i < 10; i++) await Promise.resolve();
};

describe('at boot', () => {
  it('applies config.json, custom.css and the theme files', async () => {
    const r = await rig({
      'config.json': configWith({ appearance: { accent: '#00ff00', density: 'compact' } }),
      'custom.css': 'body { color: red; }',
      'themes/mine.json': theme('mine'),
    });
    const s = r.store.getState();
    expect(s.appearance.accent).toBe('#00ff00');
    expect(s.appearance.density).toBe('compact');
    expect(s.customCss).toBe('body { color: red; }');
    expect(s.customThemes.map((t) => t.id)).toEqual(['mine']);
    expect(r.notices).toEqual([]);
  });

  it('selects a file theme by the id config.json names, so a tool can supply and select it', async () => {
    const r = await rig({
      'config.json': configWith({ appearance: { themeId: 'wallbash' } }),
      'themes/wallbash.json': theme('wallbash'),
    });
    expect(r.store.getState().appearance.themeId).toBe('wallbash');
    expect(r.store.getState().customThemes[0]?.id).toBe('wallbash');
  });

  it('does not write anything just for reading', async () => {
    const r = await rig({ 'config.json': configWith({ appearance: { accent: '#00ff00' } }) });
    await settle(r.sched);
    expect(r.port.calls).toEqual([]);
  });

  it('shows no notice and changes nothing when there are no files', async () => {
    const r = await rig();
    expect(r.store.getState().appearance).toEqual(defaultSettings().appearance);
    expect(r.notices).toEqual([]);
  });
});

describe('an outside edit', () => {
  it('config.json applies live, and is not written back', async () => {
    const r = await rig({ 'config.json': configWith() });
    const before = r.port.files.get('config.json');
    r.port.outside('config.json', configWith({ appearance: { accent: '#ff00ff' } }));
    expect(r.store.getState().appearance.accent).toBe('#ff00ff');
    await settle(r.sched);
    expect(r.port.calls).toEqual([]);
    expect(r.port.files.get('config.json')).not.toBe(before);
    expect(r.port.files.get('config.json')).toContain('#ff00ff');
  });

  it('keeps the file as the tool wrote it (no normalising rewrite)', async () => {
    const r = await rig();
    const handWritten = '{ "appearance": {"accent":"#ff00ff"} }';
    r.port.outside('config.json', handWritten);
    await settle(r.sched);
    expect(r.port.files.get('config.json')).toBe(handWritten);
  });

  it('custom.css applies live and is sanitised', async () => {
    const r = await rig();
    r.port.outside('custom.css', '@import url(https://evil.example/x.css);\na { color: red; }');
    expect(r.store.getState().customCss).not.toContain('evil.example');
    expect(r.store.getState().customCss).toContain('color: red');
  });

  it('a theme file that changes while selected repaints with the new tokens', async () => {
    const r = await rig({
      'config.json': configWith({ appearance: { themeId: 'wallbash' } }),
      'themes/wallbash.json': theme('wallbash', '#111111'),
    });
    r.port.outside('themes/wallbash.json', theme('wallbash', '#222222'));
    const t = r.store.getState().customThemes.find((x) => x.id === 'wallbash');
    expect(t?.tokens.accent).toBe('#222222');
    expect(r.store.getState().appearance.themeId).toBe('wallbash');
  });

  it('a new theme file selected by config.json takes effect when it appears', async () => {
    const r = await rig({ 'config.json': configWith({ appearance: { themeId: 'wallbash' } }) });
    expect(r.store.getState().appearance.themeId).toBe('dusk');
    r.port.outside('themes/wallbash.json', theme('wallbash'));
    expect(r.store.getState().appearance.themeId).toBe('wallbash');
  });

  it('a selected theme file that disappears falls back to Dusk with a notice, and returns with it', async () => {
    const r = await rig({
      'config.json': configWith({ appearance: { themeId: 'wallbash' } }),
      'themes/wallbash.json': theme('wallbash'),
    });
    r.port.outside('themes/wallbash.json', null);
    // Not at once: a tool may be replacing the file.
    expect(r.store.getState().appearance.themeId).toBe('wallbash');
    expect(r.notices).toEqual([]);
    await settle(r.sched, SETTLE_MS + 50);
    expect(r.store.getState().appearance.themeId).toBe('dusk');
    expect(r.notices.join('\n')).toContain('wallbash');
    expect(r.port.calls, 'the fallback is not written over config.json').toEqual([]);
    expect(r.port.files.get('config.json')).toContain('wallbash');
    r.port.outside('themes/wallbash.json', theme('wallbash'));
    expect(r.store.getState().appearance.themeId).toBe('wallbash');
  });

  it('config.json naming another theme changes the selection', async () => {
    const r = await rig({ 'themes/a.json': theme('a'), 'themes/b.json': theme('b') });
    r.port.outside('config.json', configWith({ appearance: { themeId: 'b' } }));
    expect(r.store.getState().appearance.themeId).toBe('b');
  });
});

describe('a bad file', () => {
  it('config.json keeps the last good values and names the file and the error', async () => {
    const r = await rig({ 'config.json': configWith({ appearance: { accent: '#00ff00' } }) });
    r.port.outside('config.json', '{ "appearance": ');
    expect(r.store.getState().appearance.accent).toBe('#00ff00');
    await settle(r.sched, SETTLE_MS + 50);
    expect(r.store.getState().appearance.accent).toBe('#00ff00');
    expect(r.notices).toHaveLength(1);
    expect(r.notices[0]).toContain('config.json');
    expect(r.notices[0]).toContain('not valid JSON');
    r.port.outside('config.json', configWith({ appearance: { accent: '#0000ff' } }));
    expect(r.store.getState().appearance.accent).toBe('#0000ff');
  });

  it('says it once, not on every identical event', async () => {
    const r = await rig({ 'config.json': configWith() });
    r.port.outside('config.json', '{');
    r.port.outside('config.json', '{');
    await settle(r.sched, SETTLE_MS + 50);
    await settle(r.sched, SETTLE_MS + 50);
    expect(r.notices).toHaveLength(1);
  });

  it('a theme that fails the import validation is named and not applied', async () => {
    const r = await rig({ 'themes/good.json': theme('good') });
    r.port.outside(
      'themes/bad.json',
      JSON.stringify({ id: 'bad', name: 'Bad', tokens: { nope: 'x' } }),
    );
    await settle(r.sched, SETTLE_MS + 50);
    expect(r.notices.join('\n')).toContain('themes/bad.json');
    expect(r.store.getState().customThemes.map((t) => t.id)).toEqual(['good']);
  });

  it('a theme file with bad JSON keeps the theme it had', async () => {
    const r = await rig({ 'themes/t.json': theme('t', '#123456') });
    r.port.outside('themes/t.json', '{broken');
    await settle(r.sched, SETTLE_MS + 50);
    expect(r.notices.join('\n')).toContain('themes/t.json');
    expect(r.store.getState().customThemes[0]?.tokens.accent).toBe('#123456');
  });

  it('a theme may not take a built-in id', async () => {
    const r = await rig();
    r.port.outside('themes/dusk.json', theme('dusk'));
    await settle(r.sched, SETTLE_MS + 50);
    expect(r.notices.join('\n')).toContain('themes/dusk.json');
    expect(r.store.getState().customThemes).toEqual([]);
  });

  describe('a write that has not finished (HyDE moves a file in across filesystems)', () => {
    it('an empty or half-written theme file is silent, and the last good theme stays', async () => {
      const full = theme('wallbash', '#222222');
      const r = await rig({
        'config.json': configWith({ appearance: { themeId: 'wallbash' } }),
        'themes/wallbash.json': theme('wallbash', '#111111'),
      });
      r.port.outside('themes/wallbash.json', '');
      await settle(r.sched, 100);
      r.port.outside('themes/wallbash.json', full.slice(0, full.length / 2));
      await settle(r.sched, 100);
      expect(r.notices).toEqual([]);
      expect(r.store.getState().appearance.themeId).toBe('wallbash');
      expect(r.store.getState().customThemes[0]?.tokens.accent).toBe('#111111');
      r.port.outside('themes/wallbash.json', full);
      await settle(r.sched, SETTLE_MS * 3);
      expect(r.notices).toEqual([]);
      expect(r.store.getState().customThemes[0]?.tokens.accent).toBe('#222222');
    });

    it('a truncated config.json followed by the whole one is silent', async () => {
      const r = await rig({ 'config.json': configWith({ appearance: { accent: '#00ff00' } }) });
      r.port.outside('config.json', '');
      r.port.outside('config.json', '{ "appearance": { "acc');
      r.port.outside('config.json', configWith({ appearance: { accent: '#0000ff' } }));
      await settle(r.sched, SETTLE_MS * 3);
      expect(r.notices).toEqual([]);
      expect(r.store.getState().appearance.accent).toBe('#0000ff');
    });

    it('a file that is still bad once writes have settled is told about, once', async () => {
      const r = await rig({ 'themes/t.json': theme('t') });
      r.port.outside('themes/t.json', '{"id": "t"');
      await settle(r.sched, SETTLE_MS - 100);
      expect(r.notices).toEqual([]);
      await settle(r.sched, 200);
      expect(r.notices).toHaveLength(1);
      expect(r.notices[0]).toContain('themes/t.json');
    });
  });

  describe('a rewrite of the selected theme file', () => {
    it('never shows the missing-theme notice or Dusk, whether replaced at once or removed then created', async () => {
      const r = await rig({
        'config.json': configWith({ appearance: { themeId: 'wallbash' } }),
        'themes/wallbash.json': theme('wallbash', '#111111'),
      });
      const seen: string[] = [];
      r.store.subscribe((s) => seen.push(s.appearance.themeId));
      r.port.outside('themes/wallbash.json', theme('wallbash', '#222222'));
      r.port.outside('themes/wallbash.json', null);
      await settle(r.sched, 100);
      r.port.outside('themes/wallbash.json', theme('wallbash', '#333333'));
      await settle(r.sched, SETTLE_MS * 3);
      expect(r.notices).toEqual([]);
      expect(seen.filter((id) => id !== 'wallbash')).toEqual([]);
      expect(r.store.getState().customThemes[0]?.tokens.accent).toBe('#333333');
    });

    it('config.json arriving before the theme file it names does not flash Dusk or complain', async () => {
      const r = await rig({ 'themes/other.json': theme('other') });
      r.port.outside('themes/other.json', theme('other'));
      r.store.getState().update('appearance', { themeId: 'other' });
      await settle(r.sched);
      const seen: string[] = [];
      r.store.subscribe((s) => seen.push(s.appearance.themeId));
      r.port.outside('config.json', configWith({ appearance: { themeId: 'wallbash' } }));
      await settle(r.sched, 100);
      r.port.outside('themes/wallbash.json', theme('wallbash'));
      await settle(r.sched, SETTLE_MS * 3);
      expect(r.notices).toEqual([]);
      expect(seen).not.toContain('dusk');
      expect(r.store.getState().appearance.themeId).toBe('wallbash');
    });
  });

  it('notes about ignored settings are shown, once', async () => {
    const r = await rig({ 'config.json': configWith({ appearance: { fontScale: 1.2 } }) });
    expect(r.notices.join('\n')).toContain('appearance.fontScale');
  });
});

describe('a change in the app', () => {
  it('lands in config.json after the debounce, once', async () => {
    const r = await rig({ 'config.json': configWith() });
    r.store.getState().update('appearance', { accent: '#abcdef' });
    r.store.getState().update('appearance', { density: 'compact' });
    expect(r.port.calls).toEqual([]);
    await settle(r.sched);
    expect(r.port.calls).toEqual([{ op: 'write', rel: 'config.json' }]);
    const written = JSON.parse(r.port.files.get('config.json') ?? '{}') as {
      appearance: { accent: string; density: string };
    };
    expect(written.appearance).toMatchObject({ accent: '#abcdef', density: 'compact' });
  });

  it('is not echoed back as an outside edit', async () => {
    const r = await rig();
    r.store.getState().update('appearance', { accent: '#abcdef' });
    await settle(r.sched);
    expect(r.port.calls).toHaveLength(1);
    await settle(r.sched, 1000);
    expect(r.port.calls).toHaveLength(1);
    expect(r.notices).toEqual([]);
  });

  it('creates config.json when there was none, and keeps unknown keys already in it', async () => {
    const r = await rig({ 'config.json': JSON.stringify({ version: 1, mine: { keep: true } }) });
    r.store.getState().update('behaviour', { markdown: false });
    await settle(r.sched);
    const written = JSON.parse(r.port.files.get('config.json') ?? '{}') as {
      mine: unknown;
      behaviour: { markdown: boolean };
    };
    expect(written.mine).toEqual({ keep: true });
    expect(written.behaviour.markdown).toBe(false);
  });

  it('writes the theme the user picked, not a fallback', async () => {
    const r = await rig({
      'config.json': configWith({ appearance: { themeId: 'wallbash' } }),
      'themes/wallbash.json': theme('wallbash'),
    });
    r.port.outside('themes/wallbash.json', null);
    await settle(r.sched, SETTLE_MS + 50);
    expect(r.store.getState().appearance.themeId).toBe('dusk');
    r.store.getState().update('appearance', { accent: '#abcdef' });
    await settle(r.sched);
    const written = JSON.parse(r.port.files.get('config.json') ?? '{}') as {
      appearance: { themeId: string; accent: string };
    };
    expect(written.appearance.accent).toBe('#abcdef');
    expect(written.appearance.themeId).toBe('wallbash');
  });

  it('picking a theme in the app is the new selection', async () => {
    const r = await rig({ 'config.json': configWith({ appearance: { themeId: 'wallbash' } }) });
    r.store.getState().update('appearance', { themeId: 'linen' });
    await settle(r.sched);
    const written = JSON.parse(r.port.files.get('config.json') ?? '{}') as {
      appearance: { themeId: string };
    };
    expect(written.appearance.themeId).toBe('linen');
  });

  it('does not overwrite an outside edit that landed since the last read', async () => {
    const r = await rig({ 'config.json': configWith({ appearance: { accent: '#111111' } }) });
    // An outside write the window has not been told about yet (inside the watcher's debounce).
    r.port.files.set('config.json', configWith({ appearance: { accent: '#222222', zoom: 1.2 } }));
    r.store.getState().update('appearance', { density: 'compact' });
    await settle(r.sched);
    const written = JSON.parse(r.port.files.get('config.json') ?? '{}') as {
      appearance: { accent: string; zoom: number; density: string };
    };
    expect(written.appearance).toMatchObject({ accent: '#222222', zoom: 1.2, density: 'compact' });
    expect(r.store.getState().appearance).toMatchObject({
      accent: '#222222',
      zoom: 1.2,
      density: 'compact',
    });
  });

  it('a field the user changed wins over the same field changed outside', async () => {
    const r = await rig({ 'config.json': configWith({ appearance: { accent: '#111111' } }) });
    r.port.files.set('config.json', configWith({ appearance: { accent: '#222222' } }));
    r.store.getState().update('appearance', { accent: '#333333' });
    await settle(r.sched);
    expect(r.port.files.get('config.json')).toContain('#333333');
    expect(r.store.getState().appearance.accent).toBe('#333333');
  });

  it('writes custom CSS to custom.css', async () => {
    const r = await rig();
    r.store.getState().setCustomCss('a { color: blue; }');
    await settle(r.sched);
    expect(r.port.files.get('custom.css')).toBe('a { color: blue; }');
  });

  it('writes an imported theme to themes/<id>.json and removes it with the theme', async () => {
    const r = await rig();
    r.store.getState().saveCustomTheme({
      id: 'mine',
      name: 'Mine',
      kind: 'dark',
      tokens: { accent: '#445566' },
      css: '',
    });
    await settle(r.sched);
    expect(JSON.parse(r.port.files.get('themes/mine.json') ?? '{}')).toMatchObject({ id: 'mine' });
    r.store.getState().removeCustomTheme('mine');
    await settle(r.sched);
    expect(r.port.files.has('themes/mine.json')).toBe(false);
  });

  it('removes the file a theme came from, whatever its file name', async () => {
    const r = await rig({ 'themes/wallbash.json': theme('wallbash') });
    r.store.getState().removeCustomTheme('wallbash');
    await settle(r.sched);
    expect(r.port.files.has('themes/wallbash.json')).toBe(false);
  });

  it('writes plugin on/off to config.json and never a plugin’s own settings', async () => {
    const r = await rig();
    r.store.getState().setPluginEnabled('vim-mode', true);
    r.store.getState().setPluginSetting('keyword-alerts', 'keywords', 'dinner with Alice');
    await settle(r.sched);
    const text = r.port.files.get('config.json') ?? '';
    expect(text).toContain('vim-mode');
    expect(text).not.toContain('dinner with Alice');
    expect(text).not.toContain('keyword-alerts');
  });

  it('a private setting does not write any file', async () => {
    const r = await rig();
    r.store.getState().update('connection', { account: '+15551234567' });
    await settle(r.sched);
    expect(r.port.calls).toEqual([]);
  });

  it('flush writes pending changes now', async () => {
    const r = await rig();
    r.store.getState().update('appearance', { accent: '#abcdef' });
    await r.sync.flush();
    expect(r.port.files.get('config.json')).toContain('#abcdef');
  });

  it('keeps a failed write pending, tells the user once, and retries on the next flush', async () => {
    const r = await rig();
    let fail = true;
    const write = r.port.write.bind(r.port);
    r.port.write = (rel, text, base) =>
      fail ? Promise.reject(new Error('disk full')) : write(rel, text, base);
    r.store.getState().update('appearance', { accent: '#abcdef' });
    await settle(r.sched);
    await settle(r.sched);
    expect(r.notices.filter((n) => n.includes('save'))).toHaveLength(1);
    fail = false;
    await r.sync.flush();
    expect(r.port.files.get('config.json')).toContain('#abcdef');
  });

  it('after dispose it neither writes nor listens', async () => {
    const r = await rig();
    r.sync.dispose();
    r.store.getState().update('appearance', { accent: '#abcdef' });
    await settle(r.sched);
    expect(r.port.calls).toEqual([]);
    expect(r.port.listenerCount()).toBe(0);
  });

  it('after the file is deleted outside, the next change writes it again', async () => {
    const r = await rig({ 'config.json': configWith() });
    r.port.outside('config.json', null);
    r.store.getState().update('appearance', { accent: '#abcdef' });
    await settle(r.sched);
    expect(r.port.files.get('config.json')).toContain('#abcdef');
  });
});

describe('the files and the settings stay in step', () => {
  it('what the app writes, an outside reader sees as the same settings', async () => {
    const r = await rig();
    r.store.getState().update('appearance', { accent: '#abcdef', fontSize: 17 });
    r.store.getState().setKeybind('core.createSpace', 'Mod+Shift+N');
    await settle(r.sched);
    const fresh = await rig({ 'config.json': r.port.files.get('config.json') ?? '' });
    expect(splitSettings(fresh.store.getState()).config).toEqual(
      splitSettings(r.store.getState()).config,
    );
  });

  it('serialising the defaults and reading them back is a no-op', async () => {
    const text = serializeConfigJson(splitSettings(defaultSettings()).config, NO_EXTRA);
    const r = await rig({ 'config.json': text });
    expect(splitSettings(r.store.getState()).config).toEqual(
      splitSettings(defaultSettings()).config,
    );
  });
});
