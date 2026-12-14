import { describe, expect, it } from 'vitest';
import {
  createMemoryStorage,
  loadVersioned,
  writeVersioned,
  type KeyValueStorage,
} from '@/core/persistence';
import {
  createSettingsSchema,
  defaultSettings,
  settingsSchema,
  splitSettings,
  type Settings,
} from '@/core/stores';
import { parseConfigJson } from './configFile';
import { createMemoryConfigTier } from './memoryPort';
import { prepareConfigTier } from './migrate';

const legacy = (): Settings => {
  const d = defaultSettings();
  return {
    ...d,
    appearance: { ...d.appearance, accent: '#00ff88', density: 'compact', themeId: 'mine' },
    notifications: { ...d.notifications, mode: 'mentions' },
    keybinds: { 'core.createSpace': 'Mod+Shift+N' },
    plugins: {
      'keyword-alerts': { enabled: true, settings: { keywords: 'dinner with Alice' } },
      'vim-mode': { enabled: false, settings: {} },
    },
    customCss: 'a { color: red; }',
    customThemes: [
      { id: 'mine', name: 'Mine', kind: 'dark', tokens: { accent: '#445566' }, css: '' },
    ],
    connection: {
      ...d.connection,
      backend: 'signal-cli',
      account: '+15551234567',
      desktop: { ...d.connection.desktop, account: '+15551234567' },
    },
  };
};

const storageWith = (s: Settings): KeyValueStorage => {
  const storage = createMemoryStorage();
  writeVersioned(storage, settingsSchema, s);
  return storage;
};

const storedData = (storage: KeyValueStorage): Record<string, unknown> =>
  (JSON.parse(storage.getItem(settingsSchema.key) ?? '{}') as { data: Record<string, unknown> })
    .data;

describe('migrating config-tier settings out of the encrypted store', () => {
  it('does nothing on a fresh install (no legacy keys, no files)', async () => {
    const port = createMemoryConfigTier();
    const storage = createMemoryStorage();
    const result = await prepareConfigTier({ port, storage });
    expect(port.calls).toEqual([]);
    expect(result.notices).toEqual([]);
    expect(storage.getItem(settingsSchema.key)).toBeNull();
  });

  it('moves the config keys into the files, then drops them from the encrypted store', async () => {
    const port = createMemoryConfigTier();
    const storage = storageWith(legacy());
    const result = await prepareConfigTier({ port, storage });

    expect(result.notices).toEqual([]);
    const config = parseConfigJson(port.files.get('config.json') ?? '').data;
    expect(config.appearance).toMatchObject({
      accent: '#00ff88',
      density: 'compact',
      themeId: 'mine',
    });
    expect(config.notifications.mode).toBe('mentions');
    expect(config.keybinds).toEqual({ 'core.createSpace': 'Mod+Shift+N' });
    expect(config.pluginEnabled).toEqual({ 'keyword-alerts': true, 'vim-mode': false });
    expect(port.files.get('custom.css')).toBe('a { color: red; }');
    expect(JSON.parse(port.files.get('themes/mine.json') ?? '{}')).toMatchObject({ id: 'mine' });
    // The files are what the window boots from.
    expect(result.snapshot.config.text).toBe(port.files.get('config.json'));

    const data = storedData(storage);
    for (const key of [
      'appearance',
      'notifications',
      'behaviour',
      'keybinds',
      'customCss',
      'customThemes',
    ])
      expect(data, key).not.toHaveProperty(key);
    expect(JSON.stringify(data)).not.toContain('"enabled"');
  });

  it('keeps everything private in the encrypted store, untouched', async () => {
    const storage = storageWith(legacy());
    await prepareConfigTier({ port: createMemoryConfigTier(), storage });
    const reloaded = loadVersioned(storage, createSettingsSchema());
    expect(reloaded.connection.account).toBe('+15551234567');
    expect(reloaded.connection.desktop.account).toBe('+15551234567');
    expect(reloaded.plugins['keyword-alerts']?.settings).toEqual({ keywords: 'dinner with Alice' });
  });

  it('writes nothing private into any file', async () => {
    const port = createMemoryConfigTier();
    await prepareConfigTier({ port, storage: storageWith(legacy()) });
    const everything = [...port.files.values()].join('\n');
    expect(everything).not.toContain('+15551234567');
    expect(everything).not.toContain('dinner with Alice');
    expect(everything).not.toContain('signal-cli');
  });

  it('writes config.json last, so its existence means the rest is there', async () => {
    const port = createMemoryConfigTier();
    await prepareConfigTier({ port, storage: storageWith(legacy()) });
    const writes = port.calls.map((c) => c.rel);
    expect(writes[writes.length - 1]).toBe('config.json');
  });

  it('is idempotent: a second run changes nothing', async () => {
    const port = createMemoryConfigTier();
    const storage = storageWith(legacy());
    await prepareConfigTier({ port, storage });
    const files = new Map(port.files);
    const stored = storage.getItem(settingsSchema.key);
    const calls = port.calls.length;
    const again = await prepareConfigTier({ port, storage });
    expect(port.calls.length).toBe(calls);
    expect([...port.files]).toEqual([...files]);
    expect(storage.getItem(settingsSchema.key)).toBe(stored);
    expect(again.notices).toEqual([]);
  });

  it('survives an interruption before config.json is written: nothing is dropped, the next run finishes', async () => {
    const port = createMemoryConfigTier();
    const storage = storageWith(legacy());
    const before = storage.getItem(settingsSchema.key);
    const write = port.write.bind(port);
    port.write = (rel, text, base) =>
      rel === 'config.json' ? Promise.reject(new Error('killed')) : write(rel, text, base);
    await expect(prepareConfigTier({ port, storage })).rejects.toThrow('killed');
    expect(storage.getItem(settingsSchema.key)).toBe(before);
    expect(port.files.has('config.json')).toBe(false);

    port.write = write;
    const result = await prepareConfigTier({ port, storage });
    expect(result.notices).toEqual([]);
    expect(port.files.has('config.json')).toBe(true);
    expect(storedData(storage)).not.toHaveProperty('appearance');
  });

  it('survives an interruption after the files are written but before the store is cleaned, silently', async () => {
    const port = createMemoryConfigTier();
    const storage = storageWith(legacy());
    const setItem = storage.setItem.bind(storage);
    storage.setItem = () => {
      throw new Error('killed');
    };
    await expect(prepareConfigTier({ port, storage })).rejects.toThrow('killed');
    expect(port.files.has('config.json')).toBe(true);
    expect(storedData(storage)).toHaveProperty('appearance');

    storage.setItem = setItem;
    const result = await prepareConfigTier({ port, storage });
    expect(result.notices, 'the same values: no "existing config" notice').toEqual([]);
    expect(storedData(storage)).not.toHaveProperty('appearance');
  });

  it('does not drop anything when the files read back differently', async () => {
    const port = createMemoryConfigTier();
    const storage = storageWith(legacy());
    const before = storage.getItem(settingsSchema.key);
    const real = port.read.bind(port);
    let reads = 0;
    // The first read (before anything is written) is true; the read-back is wrong.
    port.read = async () => {
      reads++;
      const s = await real();
      const wrong = { text: '{"version":1}', raw: '{"version":1}', error: null };
      return reads === 1 ? s : { ...s, config: wrong };
    };
    const result = await prepareConfigTier({ port, storage });
    expect(storage.getItem(settingsSchema.key)).toBe(before);
    expect(result.notices.join('\n')).toMatch(/could not|couldn’t|not moved/iu);
  });

  it('lets an existing config.json win, leaves a one-time notice, and still carries over themes and CSS the files lack', async () => {
    const port = createMemoryConfigTier({
      'config.json': JSON.stringify({ version: 1, appearance: { accent: '#ff0000' } }),
    });
    const storage = storageWith(legacy());
    const result = await prepareConfigTier({ port, storage });

    expect(result.notices).toHaveLength(1);
    expect(result.notices[0]).toMatch(/existing/iu);
    // The dotfiles file is untouched.
    expect(port.files.get('config.json')).toBe(
      JSON.stringify({ version: 1, appearance: { accent: '#ff0000' } }),
    );
    expect(port.calls.map((c) => c.rel)).not.toContain('config.json');
    // What the files lacked comes across, so stripping the store loses nothing.
    expect(port.files.get('custom.css')).toBe('a { color: red; }');
    expect(port.files.has('themes/mine.json')).toBe(true);
    expect(storedData(storage)).not.toHaveProperty('appearance');

    const again = await prepareConfigTier({ port, storage });
    expect(again.notices, 'one time only').toEqual([]);
  });

  it('does not overwrite a theme file or custom.css that already exists', async () => {
    const port = createMemoryConfigTier({
      'config.json': JSON.stringify({ version: 1 }),
      'custom.css': '/* theirs */',
      'themes/mine.json': JSON.stringify({ id: 'mine', name: 'Theirs', kind: 'dark', tokens: {} }),
    });
    await prepareConfigTier({ port, storage: storageWith(legacy()) });
    expect(port.files.get('custom.css')).toBe('/* theirs */');
    expect(port.files.get('themes/mine.json')).toContain('Theirs');
    expect(port.calls).toEqual([]);
  });

  it('leaves the encrypted store alone when config.json is there but bad', async () => {
    const port = createMemoryConfigTier({ 'config.json': '{ broken' });
    const storage = storageWith(legacy());
    const before = storage.getItem(settingsSchema.key);
    const result = await prepareConfigTier({ port, storage });
    expect(storage.getItem(settingsSchema.key)).toBe(before);
    expect(port.files.get('config.json')).toBe('{ broken');
    expect(result.notices.join('\n')).toContain('config.json');
  });

  it('splitting then merging what it moved gives the same settings', async () => {
    const port = createMemoryConfigTier();
    const storage = storageWith(legacy());
    await prepareConfigTier({ port, storage });
    const priv = loadVersioned(storage, createSettingsSchema());
    expect(priv.connection).toEqual(legacy().connection);
    expect(splitSettings(priv).private.pluginSettings['keyword-alerts']).toEqual({
      keywords: 'dinner with Alice',
    });
  });
});
