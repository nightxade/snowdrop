/**
 * The classification of every persisted setting into the plain, watched config tier or the
 * encrypted private tier (docs/agents/ENCRYPTION.md, "Two tiers"). The rule: config only if the value
 * cannot name or reveal a person, conversation or message; unknown means private.
 */
import { describe, expect, it } from 'vitest';
import { defaultSettings, type Settings } from './settings';
import {
  CAN_HOLD_IDENTIFYING_DATA,
  SETTINGS_TIERS,
  mergeSettings,
  splitSettings,
  tierOf,
  type SettingShape,
} from './settingsTiers';

/** A settings object with every dynamic container populated, so every leaf path exists. */
function populated(): Settings {
  const d = defaultSettings();
  return {
    ...d,
    keybinds: { 'core.createSpace': 'Mod+Shift+N' },
    plugins: {
      'keyword-alerts': { enabled: true, settings: { keywords: 'dinner with Alice' } },
    },
    customCss: 'body { color: red; }',
    customThemes: [
      { id: 'mine', name: 'Mine', kind: 'dark', tokens: { accent: '#ff0000' }, css: '' },
    ],
    connection: {
      ...d.connection,
      backend: 'signal-cli',
      account: '+15551234567',
      desktop: { ...d.connection.desktop, account: '+15551234567' },
    },
  };
}

/** Every leaf path of a settings object; the containers whose keys are data are one wildcard each. */
function leafPaths(value: unknown, path = ''): string[] {
  if (path === 'keybinds' || path === 'customThemes' || path === 'customCss') return [path];
  if (path === 'plugins') {
    return Object.values(value as Record<string, unknown>).flatMap((entry) =>
      Object.keys(entry as object).map((k) => `plugins.*.${k}`),
    );
  }
  if (path === 'plugins.*.settings') return [path];
  if (typeof value === 'object' && value !== null && !Array.isArray(value)) {
    return Object.entries(value).flatMap(([k, v]) => leafPaths(v, path ? `${path}.${k}` : k));
  }
  return [path];
}

describe('the classification table', () => {
  it('classifies every key of the settings schema', () => {
    const missing = [...new Set(leafPaths(populated()))].filter(
      (p) => !SETTINGS_TIERS.some((e) => e.path === p),
    );
    expect(missing).toEqual([]);
  });

  it('has no entry for a key the schema does not have', () => {
    const real = new Set(leafPaths(populated()));
    const stale = SETTINGS_TIERS.filter((e) => !real.has(e.path)).map((e) => e.path);
    expect(stale).toEqual([]);
  });

  it('gives every entry a reason of its own', () => {
    for (const e of SETTINGS_TIERS) expect(e.reason.trim().length, e.path).toBeGreaterThan(12);
    expect(new Set(SETTINGS_TIERS.map((e) => e.reason)).size).toBe(SETTINGS_TIERS.length);
  });

  it('lists each path once', () => {
    const paths = SETTINGS_TIERS.map((e) => e.path);
    expect(new Set(paths).size).toBe(paths.length);
  });

  it('treats an unknown key as private', () => {
    expect(tierOf('somethingNew')).toBe('private');
    expect(tierOf('appearance.somethingNew')).toBe('private');
    expect(tierOf('plugins.some-plugin.settings')).toBe('private');
    expect(tierOf('plugins.some-plugin.enabled')).toBe('config');
    expect(tierOf('appearance.accent')).toBe('config');
    expect(tierOf('connection.account')).toBe('private');
  });

  it('puts no value that can hold a person, conversation or message in the config tier', () => {
    const bad = SETTINGS_TIERS.filter(
      (e) => e.tier === 'config' && CAN_HOLD_IDENTIFYING_DATA[e.shape],
    ).map((e) => `${e.path}: ${e.shape}`);
    expect(bad).toEqual([]);
  });

  it('classifies showAvatars as a boolean config setting and the old key as gone', () => {
    const entry = SETTINGS_TIERS.find((e) => e.path === 'appearance.showAvatars');
    expect(entry?.tier).toBe('config');
    expect(entry?.shape).toBe('boolean');
    expect(SETTINGS_TIERS.some((e) => e.path === 'appearance.showAvatarsInCompact')).toBe(false);
    expect(SETTINGS_TIERS.some((e) => e.path === 'appearance.density')).toBe(false);
  });

  it('knows by type which shapes can hold identifying data', () => {
    const risky: SettingShape[] = ['text', 'account', 'url', 'path', 'plugin-settings', 'id-map'];
    for (const shape of risky) expect(CAN_HOLD_IDENTIFYING_DATA[shape], shape).toBe(true);
    const safe: SettingShape[] = ['boolean', 'enum', 'number', 'hex-colour', 'theme-id', 'css'];
    for (const shape of safe) expect(CAN_HOLD_IDENTIFYING_DATA[shape], shape).toBe(false);
  });

  it('keeps the expected config and private keys where the brief put them', () => {
    const config = [
      'appearance.themeId',
      'appearance.accent',
      'appearance.zoom',
      'appearance.fontSize',
      'appearance.showAvatars',
      'appearance.saturation',
      'customThemes',
      'customCss',
      'keybinds',
      'behaviour.enterToSend',
      'notifications.mode',
      'plugins.*.enabled',
    ];
    for (const p of config) expect(tierOf(p), p).toBe('config');
    const priv = [
      'plugins.*.settings',
      'connection.account',
      'connection.desktop.account',
      'connection.desktop.binaryPath',
      'connection.daemonUrl',
    ];
    for (const p of priv) expect(tierOf(p), p).toBe('private');
  });
});

describe('splitting and merging', () => {
  it('splits the settings into two parts that merge back to the same settings', () => {
    const s = populated();
    const { config, private: priv } = splitSettings(s);
    expect(mergeSettings(config, priv)).toEqual(s);
  });

  it('keeps everything private out of the config part', () => {
    const { config } = splitSettings(populated());
    const text = JSON.stringify(config);
    expect(text).not.toContain('+15551234567');
    expect(text).not.toContain('dinner with Alice');
    expect(text).not.toContain('signal-cli');
    expect(config.pluginEnabled).toEqual({ 'keyword-alerts': true });
  });

  it('keeps everything config out of the private part', () => {
    const { private: priv } = splitSettings(populated());
    const text = JSON.stringify(priv);
    expect(text).toContain('dinner with Alice');
    expect(text).toContain('+15551234567');
    expect(text).not.toContain('Mod+Shift+N');
    expect(text).not.toContain('body { color');
    expect(text).not.toContain('#ff0000');
    expect(text).not.toContain('"enabled"');
  });

  it('does not invent an enabled flag for a plugin the user never toggled', () => {
    const s = defaultSettings();
    s.plugins = { 'clear-urls': { settings: { extraParams: 'ref' } } };
    const { config, private: priv } = splitSettings(s);
    expect(config.pluginEnabled).toEqual({});
    expect(mergeSettings(config, priv).plugins).toEqual(s.plugins);
  });

  it('merges a plugin that only appears in the config tier', () => {
    const { config, private: priv } = splitSettings(defaultSettings());
    const merged = mergeSettings({ ...config, pluginEnabled: { 'vim-mode': false } }, priv);
    expect(merged.plugins['vim-mode']).toEqual({ enabled: false, settings: {} });
  });
});
