import { describe, expect, it } from 'vitest';
import { createMemoryStorage, loadVersioned } from '@/core/persistence';
import { ownValue, withFrozenPrototype } from '@/test/frozenPrototype';
import {
  createSettingsStore,
  DEFAULT_DESKTOP_CONNECTION,
  defaultSettings,
  parseSettings,
  settingsSchema,
} from './settings';

describe('settingsStore', () => {
  it('updates sections immutably', () => {
    const store = createSettingsStore();
    const before = store.getState().behaviour;
    store.getState().update('appearance', { zoom: 1.2 });
    expect(store.getState().appearance.zoom).toBe(1.2);
    expect(store.getState().behaviour).toBe(before);
  });

  it('resets a plugin to its defaults but keeps the keys it is told to', () => {
    const store = createSettingsStore();
    store.getState().setPluginSetting('p', 'x', 1);
    store.getState().setPluginSetting('p', 'seen', true);
    store.getState().resetPluginSettings('p', ['seen']);
    expect(store.getState().plugins.p?.settings).toEqual({ seen: true });
    const after = store.getState().plugins;
    store.getState().resetPluginSettings('p', ['seen']);
    expect(store.getState().plugins).toBe(after);
    store.getState().resetPluginSettings('p');
    expect(store.getState().plugins.p?.settings).toEqual({});
  });

  it('manages plugin entries and keybinds', () => {
    const store = createSettingsStore();
    store.getState().setPluginSetting('p', 'x', 1);
    // Changing a setting must not decide enablement (the plugin default still applies).
    expect(store.getState().plugins.p).toEqual({ settings: { x: 1 } });
    store.getState().setPluginEnabled('p', true);
    expect(store.getState().plugins.p).toEqual({ enabled: true, settings: { x: 1 } });
    store.getState().setKeybind('switcher.open', 'Mod+P');
    store.getState().setKeybind('switcher.open', null);
    expect(store.getState().keybinds).toEqual({});
  });

  it('parses field-by-field, clamping and falling back per field', () => {
    const parsed = parseSettings({
      appearance: {
        themeId: 'linen',
        accent: 'red',
        fontSize: 99,
        density: 'huge',
        clock24h: false,
      },
      behaviour: 'nope',
      plugins: { a: { enabled: true, settings: { k: 'v' } }, b: 3, c: { enabled: 'yes' } },
      keybinds: { x: 'Mod+X', y: 2 },
    });
    const d = defaultSettings();
    expect(parsed.appearance).toEqual({
      ...d.appearance,
      themeId: 'linen',
      fontSize: 24,
      clock24h: false,
    });
    expect(parsed.behaviour).toEqual(d.behaviour);
    expect(parsed.plugins).toEqual({
      a: { enabled: true, settings: { k: 'v' } },
      c: { settings: {} },
    });
    expect(parsed.keybinds).toEqual({ x: 'Mod+X' });
    expect(parseSettings(null)).toEqual(d);
  });

  it('migrates v1 connection settings (account, proxy URL) and keeps custom URLs', () => {
    const v1 = (daemonUrl: string) =>
      createMemoryStorage({
        'snowdrop.settings': JSON.stringify({
          v: 1,
          data: { connection: { backend: 'signal-cli', daemonUrl, mockLiveliness: false } },
        }),
      });
    expect(loadVersioned(v1('http://127.0.0.1:8080'), settingsSchema).connection).toEqual({
      backend: 'signal-cli',
      daemonUrl: '/signal-cli',
      account: null,
      mockLiveliness: false,
      desktop: DEFAULT_DESKTOP_CONNECTION,
    });
    expect(loadVersioned(v1('http://10.0.0.2:9000'), settingsSchema).connection.daemonUrl).toBe(
      'http://10.0.0.2:9000',
    );
    expect(
      parseSettings({ connection: { account: '+15550000000', daemonUrl: '  ' } }).connection,
    ).toMatchObject({ account: '+15550000000', daemonUrl: '/signal-cli' });
  });
  it('defaults focusComposerOnOpen to off and parses it as a plain boolean', () => {
    const d = defaultSettings();
    expect(d.behaviour.focusComposerOnOpen).toBe(false);
    expect(parseSettings({ behaviour: { focusComposerOnOpen: true } }).behaviour).toEqual({
      ...d.behaviour,
      focusComposerOnOpen: true,
    });
    expect(parseSettings({ behaviour: { focusComposerOnOpen: 'yes' } }).behaviour).toEqual(
      d.behaviour,
    );
  });

  it('defaults verboseLogging to off and parses it as a plain boolean', () => {
    const d = defaultSettings();
    expect(d.behaviour.verboseLogging).toBe(false);
    expect(parseSettings({ behaviour: { verboseLogging: true } }).behaviour).toEqual({
      ...d.behaviour,
      verboseLogging: true,
    });
    expect(parseSettings({ behaviour: { verboseLogging: 'yes' } }).behaviour).toEqual(d.behaviour);
  });

  it('defaults closeToTray to on and parses it as a plain boolean', () => {
    const d = defaultSettings();
    expect(d.behaviour.closeToTray).toBe(true);
    expect(parseSettings({ behaviour: { closeToTray: false } }).behaviour).toEqual({
      ...d.behaviour,
      closeToTray: false,
    });
    expect(parseSettings({ behaviour: { closeToTray: 'nope' } }).behaviour).toEqual(d.behaviour);
  });

  it('defaults showReadReceipts to on and parses it as a plain boolean', () => {
    const d = defaultSettings();
    expect(d.behaviour.showReadReceipts).toBe(true);
    expect(parseSettings({ behaviour: { showReadReceipts: false } }).behaviour).toEqual({
      ...d.behaviour,
      showReadReceipts: false,
    });
    expect(parseSettings({ behaviour: { showReadReceipts: 'nope' } }).behaviour).toEqual(
      d.behaviour,
    );
  });

  it('parses the desktop connection, falling back field by field', () => {
    const parsed = parseSettings({
      connection: {
        desktop: { mode: 'external', binaryPath: 42, externalUrl: ' ' },
      },
    });
    expect(parsed.connection.desktop).toEqual({
      ...DEFAULT_DESKTOP_CONNECTION,
      mode: 'external',
    });
    expect(parseSettings({ connection: { desktop: 'nope' } }).connection.desktop).toEqual(
      DEFAULT_DESKTOP_CONNECTION,
    );
    const custom = {
      ...DEFAULT_DESKTOP_CONNECTION,
      binaryPath: '/opt/signal-cli',
    };
    expect(parseSettings({ connection: { desktop: custom } }).connection.desktop).toEqual(custom);
  });

  it('defaults linkPreviews to on and parses it as a plain boolean', () => {
    const d = defaultSettings();
    expect(d.behaviour.linkPreviews).toBe(true);
    expect(parseSettings({ behaviour: { linkPreviews: false } }).behaviour).toEqual({
      ...d.behaviour,
      linkPreviews: false,
    });
    expect(parseSettings({ behaviour: { linkPreviews: 'yes' } }).behaviour).toEqual(d.behaviour);
  });

  it('migrates v3 settings to v4, turning linkPreviews on (it had no UI toggle before)', () => {
    const load = (data: unknown) => {
      const storage = createMemoryStorage({
        'snowdrop.settings': JSON.stringify({ v: 3, data }),
      });
      return loadVersioned(storage, settingsSchema);
    };
    expect(load({ behaviour: { linkPreviews: false } }).behaviour.linkPreviews).toBe(true);
    // Missing/odd `behaviour` is tolerated, not just a present-but-false field.
    expect(load({}).behaviour.linkPreviews).toBe(true);
    expect(load({ behaviour: 'nope' }).behaviour.linkPreviews).toBe(true);
  });

  it('migrates v4 settings to v5, replacing the percentage fontScale with a pixel fontSize', () => {
    const load = (data: unknown) => {
      const storage = createMemoryStorage({
        'snowdrop.settings': JSON.stringify({ v: 4, data }),
      });
      return loadVersioned(storage, settingsSchema);
    };
    // fontSize = round(15 * fontScale), clamped to 12-20.
    expect(load({ appearance: { fontScale: 1 } }).appearance.fontSize).toBe(15);
    expect(load({ appearance: { fontScale: 1.1 } }).appearance.fontSize).toBe(17);
    expect(load({ appearance: { fontScale: 0.875 } }).appearance.fontSize).toBe(13);
    expect(load({ appearance: { fontScale: 1.25 } }).appearance.fontSize).toBe(19);
    // Garbage/missing fontScale falls back to the old default (1) -> 15px.
    expect(load({ appearance: { fontScale: 'nope' } }).appearance.fontSize).toBe(15);
    expect(load({}).appearance.fontSize).toBe(15);
    // `fontScale` itself is dropped, not merely ignored.
    expect(load({ appearance: { fontScale: 1 } }).appearance).not.toHaveProperty('fontScale');
  });

  it('parses fontSize, clamping to 12-20 and rounding to a whole pixel', () => {
    const d = defaultSettings();
    expect(parseSettings({ appearance: { fontSize: 16.4 } }).appearance.fontSize).toBe(16);
    expect(parseSettings({ appearance: { fontSize: 5 } }).appearance.fontSize).toBe(12);
    expect(parseSettings({ appearance: { fontSize: 99 } }).appearance.fontSize).toBe(24);
    expect(parseSettings({ appearance: { fontSize: 24 } }).appearance.fontSize).toBe(24);
    expect(parseSettings({ appearance: { fontSize: 'huge' } }).appearance.fontSize).toBe(
      d.appearance.fontSize,
    );
  });

  it('keeps a stored zoom as it is within the step range, and clamps outside it', () => {
    const zoom = (z: unknown) => parseSettings({ appearance: { zoom: z } }).appearance.zoom;
    expect(defaultSettings().appearance.zoom).toBe(1);
    expect(zoom(1.75)).toBe(1.75);
    expect(zoom(0.95)).toBe(0.95);
    expect(zoom(0.3)).toBe(0.67);
    expect(zoom(5)).toBe(2);
    expect(zoom('big')).toBe(1);
  });

  it('defaults the TUI shell to standard and parses it as one of the two layouts', () => {
    const d = defaultSettings();
    expect(d.appearance.shell).toBe('standard');
    expect(parseSettings({ appearance: { shell: 'tui' } }).appearance).toEqual({
      ...d.appearance,
      shell: 'tui',
    });
    // An unknown value falls back to the default rather than resetting the rest.
    expect(parseSettings({ appearance: { shell: 'retro', zoom: 1.2 } }).appearance).toEqual({
      ...d.appearance,
      zoom: 1.2,
    });
  });

  it('has no density setting: a stored one is ignored, whatever it says', () => {
    expect(defaultSettings().appearance).not.toHaveProperty('density');
    for (const density of ['compact', 'comfortable', 'huge', 3]) {
      const a = parseSettings({ appearance: { density, zoom: 1.2 } }).appearance;
      expect(a).not.toHaveProperty('density');
      expect(a).toEqual({ ...defaultSettings().appearance, zoom: 1.2 });
    }
  });

  it('defaults showAvatars to on; a stored false stays false; anything not a boolean is the default', () => {
    expect(defaultSettings().appearance.showAvatars).toBe(true);
    expect(parseSettings({ appearance: { showAvatars: true } }).appearance.showAvatars).toBe(true);
    expect(parseSettings({ appearance: { showAvatars: false } }).appearance.showAvatars).toBe(
      false,
    );
    expect(parseSettings({ appearance: { showAvatars: 'yes' } }).appearance.showAvatars).toBe(true);
    expect(parseSettings({}).appearance.showAvatars).toBe(true);
  });

  it('migrates the old showAvatarsInCompact key: a boolean carries over, anything else is the default', () => {
    const on = parseSettings({ appearance: { showAvatarsInCompact: true } }).appearance;
    expect(on.showAvatars).toBe(true);
    expect(on).not.toHaveProperty('showAvatarsInCompact');
    const off = parseSettings({ appearance: { showAvatarsInCompact: false } }).appearance;
    expect(off.showAvatars).toBe(false);
    expect(off).not.toHaveProperty('showAvatarsInCompact');
    expect(
      parseSettings({ appearance: { showAvatarsInCompact: 'no' } }).appearance.showAvatars,
    ).toBe(true);
    // The new key wins when both are present.
    expect(
      parseSettings({ appearance: { showAvatars: false, showAvatarsInCompact: true } }).appearance
        .showAvatars,
    ).toBe(false);
  });

  describe('reset', () => {
    it('resets the look and the customisations, and keeps privacy, notifications and the connection', () => {
      const store = createSettingsStore();
      const s = store.getState();
      s.update('appearance', {
        themeId: 'linen',
        saturation: 0.5,
        reducedMotion: 'on',
        strongFocus: true,
        largeTargets: true,
      });
      s.update('behaviour', {
        sendTypingIndicators: false,
        sendReadReceipts: false,
        linkPreviews: false,
      });
      s.update('notifications', { enabled: false, mode: 'none' });
      s.update('connection', { backend: 'mock', account: '+15550100' });
      s.setKeybind('switcher.open', 'Mod+P');
      s.setPluginEnabled('p', true);
      s.setCustomCss('body { color: red }');
      s.saveCustomTheme({ id: 'mine', name: 'Mine', kind: 'dark', tokens: {}, css: '' });

      store.getState().reset();

      const after = store.getState();
      const d = defaultSettings();
      expect(after.appearance).toEqual({
        ...d.appearance,
        reducedMotion: 'on',
        strongFocus: true,
        largeTargets: true,
      });
      expect(after.keybinds).toEqual({});
      expect(after.plugins).toEqual({});
      expect(after.customCss).toBe('');
      expect(after.customThemes).toEqual([]);
      expect(after.behaviour).toMatchObject({
        sendTypingIndicators: false,
        sendReadReceipts: false,
        linkPreviews: false,
      });
      expect(after.notifications).toMatchObject({ enabled: false, mode: 'none' });
      expect(after.connection).toMatchObject({ backend: 'mock', account: '+15550100' });
    });
  });

  describe('stored data', () => {
    it('parses plugin, keybind and theme-token keys that Object.prototype already has, under a frozen prototype', () => {
      const stored = JSON.parse(
        `{"plugins":{"constructor":{"enabled":true,"settings":{"toString":1}},"__proto__":{"enabled":false},"ok":{"enabled":true}},"keybinds":{"constructor":"Mod+K","valueOf":"Mod+J"},"connection":{"backend":"mock","account":"+15550100"},"customThemes":[{"id":"mine","name":"Mine","tokens":{"constructor":"x","accent":"#112233"}}]}`,
      ) as unknown;
      const parsed = withFrozenPrototype(() => parseSettings(stored));
      expect(Object.keys(parsed.plugins).sort()).toEqual(['__proto__', 'constructor', 'ok']);
      expect(Object.hasOwn(parsed.plugins, 'constructor')).toBe(true);
      expect(Object.getOwnPropertyDescriptor(parsed.plugins, 'constructor')?.value).toEqual({
        enabled: true,
        settings: { toString: 1 },
      });
      expect(ownValue(parsed.keybinds, 'constructor')).toBe('Mod+K');
      expect(ownValue(parsed.keybinds, 'valueOf')).toBe('Mod+J');
      expect(parsed.customThemes[0]?.tokens.accent).toBe('#112233');
      // The rest of the settings, the connection included, survive.
      expect(parsed.connection).toMatchObject({ backend: 'mock', account: '+15550100' });
      // And the parse did not pollute the prototype.
      expect(({} as Record<string, unknown>).enabled).toBeUndefined();
    });

    it('normalises a stored theme id that no longer exists to the default', () => {
      const store = createSettingsStore(parseSettings({ appearance: { themeId: 'gone-theme' } }));
      expect(store.getState().appearance.themeId).toBe('dusk');
    });

    it('keeps a stored theme id that is built in or imported', () => {
      expect(parseSettings({ appearance: { themeId: 'linen' } }).appearance.themeId).toBe('linen');
      const withTheme = parseSettings({
        appearance: { themeId: 'mine' },
        customThemes: [{ id: 'mine', name: 'Mine' }],
      });
      expect(withTheme.appearance.themeId).toBe('mine');
    });

    it('removes remote fetches from stored Custom CSS and imported theme CSS', () => {
      const parsed = parseSettings({
        customCss:
          '@import url("https://evil.example/a.css");\n.a { color: red; }\n.b { background: url(https://evil.example/p.png); }',
        customThemes: [
          {
            id: 'mine',
            name: 'Mine',
            css: '@import "https://evil.example/t.css";\n.c { color: blue; }',
          },
        ],
      });
      expect(parsed.customCss).not.toContain('evil.example');
      expect(parsed.customCss).toContain('.a { color: red; }');
      expect(parsed.customThemes[0]?.css).not.toContain('evil.example');
      expect(parsed.customThemes[0]?.css).toContain('.c { color: blue; }');
    });
  });
});
