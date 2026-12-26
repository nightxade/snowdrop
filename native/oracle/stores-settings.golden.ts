import { test, vi } from 'vitest';
import { createMemoryStorage, loadVersioned, writeVersioned } from '@/core/persistence/keyValue';
import { effectivePrivacy, type PhonePrivacyState } from '@/core/stores/privacy';
import {
  createSettingsStore,
  defaultSettings,
  selectSettingsData,
  settingsSchema,
  type Settings,
  type SettingsStore,
} from '@/core/stores/settings';
import {
  mergeSettings,
  selectPrivateSettingsData,
  SETTINGS_TIERS,
  splitSettings,
  tierOf,
} from '@/core/stores/settingsTiers';
import { createUiStore } from '@/core/stores/ui';
import { stepZoomSetting } from '@/core/stores/zoomSetting';
import { golden, Random } from './golden';

/** The record as written, with a plugin's fields in the order a load gives them. */
function written(data: Settings): string {
  const plugins = Object.fromEntries(
    Object.entries(data.plugins).map(([id, p]) => [
      id,
      { ...(p.enabled === undefined ? {} : { enabled: p.enabled }), settings: p.settings },
    ]),
  );
  const storage = createMemoryStorage();
  writeVersioned(storage, settingsSchema, { ...data, plugins });
  return storage.getItem(settingsSchema.key) as string;
}

const load = (raw: string) =>
  loadVersioned(createMemoryStorage({ [settingsSchema.key]: raw }), settingsSchema);

const PLUGINS = ['keyword-alerts', 'vim-mode', 'clear-urls'];
const THEMES = ['mine', 'other'];

type Op = { op: string; [key: string]: unknown };

function maker(random: Random): () => Op {
  const plugin = () => random.pick(PLUGINS);
  const theme = () => random.pick(THEMES);
  const on = () => random.chance(0.5);
  const key = () => random.pick(['a', 'b', 'seen']);
  const makers: (() => Op)[] = [
    () => ({
      op: 'keybind',
      id: random.pick(['x', 'y']),
      keys: on() ? random.pick(['Mod+K', '']) : null,
    }),
    () => ({ op: 'enable', plugin: plugin(), on: on() }),
    () => ({
      op: 'setting',
      plugin: plugin(),
      key: key(),
      value: random.pick([1, 'v', true, null, [1.5]]),
    }),
    () => ({ op: 'resetPlugin', plugin: plugin(), keep: random.list(0, 2, key) }),
    () => ({ op: 'css', css: random.pick(['', 'body { color: red; }']) }),
    () => ({ op: 'saveTheme', id: theme(), name: random.pick(['Mine', 'Yours']), light: on() }),
    () => ({ op: 'removeTheme', id: theme() }),
    () => ({ op: 'useTheme', id: random.pick(['mine', 'other', 'linen']) }),
    () => ({ op: 'resetKeybinds' }),
    () => ({ op: 'reset' }),
    () => ({ op: 'access', on: on() }),
    () => ({ op: 'privacy', on: on() }),
    () => ({ op: 'connect', account: on() ? '+15550100' : null }),
    () => ({ op: 'zoom', direction: random.pick([1, 1, -1, -1, 0]) }),
  ];
  return () => random.pick(makers)();
}

function apply(store: SettingsStore, ui: ReturnType<typeof createUiStore>, o: Op): void {
  const s = store.getState();
  const v = o as unknown as {
    id: string;
    keys: string | null;
    plugin: string;
    on: boolean;
    key: string;
    value: unknown;
    keep: string[];
    css: string;
    name: string;
    light: boolean;
    account: string | null;
    direction: 1 | -1 | 0;
  };
  switch (o.op) {
    case 'keybind':
      s.setKeybind(v.id, v.keys);
      break;
    case 'enable':
      s.setPluginEnabled(v.plugin, v.on);
      break;
    case 'setting':
      s.setPluginSetting(v.plugin, v.key, v.value);
      break;
    case 'resetPlugin':
      s.resetPluginSettings(v.plugin, v.keep);
      break;
    case 'css':
      s.setCustomCss(v.css);
      break;
    case 'saveTheme':
      s.saveCustomTheme({
        id: v.id,
        name: v.name,
        kind: v.light ? 'light' : 'dark',
        tokens: { accent: '#112233' },
        css: '',
      });
      break;
    case 'removeTheme':
      s.removeCustomTheme(v.id);
      break;
    case 'useTheme':
      s.update('appearance', { themeId: v.id, saturation: 0.5 });
      break;
    case 'resetKeybinds':
      s.resetKeybinds();
      break;
    case 'reset':
      s.reset();
      break;
    case 'access':
      s.update('appearance', { reducedMotion: v.on ? 'on' : 'off', strongFocus: v.on });
      s.update('appearance', { largeTargets: v.on, shell: 'tui' });
      break;
    case 'privacy':
      s.update('behaviour', { sendReadReceipts: v.on, linkPreviews: v.on });
      s.update('notifications', { enabled: v.on, mode: 'mentions' });
      break;
    case 'connect':
      s.update('connection', { backend: 'mock', account: v.account });
      break;
    case 'zoom':
      stepZoomSetting({ settings: store, ui }, v.direction);
      break;
  }
}

test('settings operations', () => {
  const random = new Random(71);
  const make = maker(random);
  const runs = Array.from({ length: 80 }, () => random.list(2, 20, make));
  golden('core', 'stores_settings', runs, (run) => {
    const store = createSettingsStore();
    const ui = createUiStore();
    return run.map((o) => {
      apply(store, ui, o);
      const data = selectSettingsData(store.getState());
      return {
        written: written(data),
        private: JSON.stringify(selectPrivateSettingsData(data)),
        zoom: ui.getState().zoomNotice?.percent ?? null,
      };
    });
  });
});

test('settings records', () => {
  vi.spyOn(console, 'warn').mockImplementation(() => undefined);
  const random = new Random(72);
  const junk = (): unknown =>
    random.pick<unknown>([null, true, false, 0, 7, -3, 'x', '', '  ', [], {}]);
  const maybe = (value: () => unknown) => (random.chance(0.15) ? junk() : value());
  const pick =
    (...values: unknown[]) =>
    () =>
      maybe(() => random.pick(values));
  const object = (fields: Record<string, () => unknown>) =>
    maybe(() =>
      Object.fromEntries(
        Object.entries(fields)
          .filter(() => random.chance(0.6))
          .map(([k, v]) => [k, v()]),
      ),
    );
  const flag = pick(true, false);
  const text = pick('a', ' b ', '', '/signal-cli', 'http://127.0.0.1:8080', 'x'.repeat(5000));
  const css = pick(
    'body { color: red; }',
    '@import url("https://evil.example/a.css");\n.a { color: red; }',
    '.b { background: url(https://evil.example/p.png); }',
  );
  const themeId = pick('dusk', 'linen', 'mine', 'other', 'gone', 'Bad Id', '-x');
  const appearance = () =>
    object({
      themeId,
      accent: pick('#aaBB09', 'red', '#12345', '#1234567'),
      shell: pick('tui', 'standard', 'retro'),
      fontSize: pick(16.4, 16.5, 5, 99, 13),
      fontScale: pick(1, 1.1, 0.875, 1.25, 0.1, 3, 1.03),
      zoom: pick(1.75, 0.95, 0.3, 5),
      saturation: pick(0, 0.4, 2, -1),
      reducedMotion: pick('system', 'on', 'off', 'no'),
      showAvatars: flag,
      showAvatarsInCompact: flag,
      clock24h: flag,
      strongFocus: flag,
      largeTargets: flag,
      splitHomeByType: flag,
      density: pick('compact'),
    });
  const connection = () =>
    object({
      backend: pick('mock', 'signal-cli', 'Bad', '9x', 'a'.repeat(40)),
      daemonUrl: text,
      account: pick('+15550100', ''),
      mockLiveliness: flag,
      desktop: () =>
        object({
          mode: pick('external', 'spawn', 'x'),
          binaryPath: text,
          account: text,
          externalUrl: text,
        }),
    });
  const plugin = () =>
    object({
      enabled: flag,
      settings: () => object({ a: junk, b: junk, nested: () => ({ z: [1] }) }),
    });
  const plugins = () =>
    object({
      'keyword-alerts': plugin,
      'silent-typing': plugin,
      constructor: plugin,
      'vim-mode': plugin,
    });
  const keybinds = () => object({ x: pick('Mod+K', ''), y: junk, constructor: pick('Mod+J') });
  const custom = () =>
    object({
      id: themeId,
      name: pick('Mine', '  Padded  ', 'N'.repeat(60), '🎉'.repeat(30), '  '),
      kind: pick('light', 'dark', 'x'),
      tokens: () => object({ accent: pick('#112233'), 'bg-chat': pick('red'), odd: junk }),
      css,
    });
  const data = () =>
    object({
      appearance,
      notifications: () =>
        object({
          enabled: flag,
          mode: pick('all', 'mentions', 'none', 'x'),
          sound: flag,
          showPreview: flag,
        }),
      behaviour: () =>
        object({
          enterToSend: flag,
          sendTypingIndicators: flag,
          sendReadReceipts: flag,
          showReadReceipts: flag,
          markdown: flag,
          linkPreviews: flag,
          focusComposerOnOpen: flag,
          verboseLogging: flag,
          closeToTray: flag,
        }),
      connection,
      keybinds,
      plugins,
      customCss: css,
      quickCss: css,
      customThemes: () => maybe(() => random.list(0, 3, custom)),
      unknown: junk,
    });
  const inputs = Array.from({ length: 500 }, () =>
    JSON.stringify({ v: random.pick([0, 1, 2, 3, 4, 5, 5, 5, 5, 6]), data: data() }),
  );
  golden('core', 'stores_settings_load', inputs, (raw) => written(load(raw)));
});

test('privacy', () => {
  const flags = [true, false];
  const values = [true, false, null];
  const inputs = [];
  for (const sendRead of flags)
    for (const sendTyping of flags)
      for (const showRead of flags)
        for (const previews of flags)
          for (const status of ['unsupported', 'pending', 'ready'] as const)
            for (const read of values)
              for (const typing of values)
                for (const link of values)
                  inputs.push({
                    behaviour: [sendRead, sendTyping, showRead, previews],
                    status,
                    phone: [read, typing, link],
                  });
  golden('core', 'stores_privacy', inputs, (i) => {
    const [sendReadReceipts, sendTypingIndicators, showReadReceipts, linkPreviews] =
      i.behaviour as [boolean, boolean, boolean, boolean];
    const [read, typing, link] = i.phone;
    const phone: PhonePrivacyState = {
      status: i.status,
      values: {
        readReceipts: read ?? null,
        typingIndicators: typing ?? null,
        linkPreviews: link ?? null,
        unidentifiedDeliveryIndicators: null,
      },
    };
    const e = effectivePrivacy(
      {
        ...defaultSettings().behaviour,
        sendReadReceipts,
        sendTypingIndicators,
        showReadReceipts,
        linkPreviews,
      },
      phone,
    );
    return [
      e.sendReadReceipts,
      e.sendTypingIndicators,
      e.linkPreviews,
      e.showReadReceipts,
      e.fromPhone.readReceipts,
      e.fromPhone.typingIndicators,
      e.fromPhone.linkPreviews,
      e.settled,
    ];
  });
});

test('settings tiers', () => {
  const paths = [
    ...SETTINGS_TIERS.map((e) => e.path),
    'plugins.a.enabled',
    'plugins.a.settings',
    'plugins.a.b.enabled',
    'plugins..enabled',
    'plugins.*.enabled',
    'plugins.a.other',
    'appearance.other',
    'somethingNew',
  ];
  golden('core', 'stores_tiers', [null], () => ({
    entries: SETTINGS_TIERS.map((e) => [e.path, e.tier, e.shape, e.reason]),
    tiers: paths.map((p) => [p, tierOf(p)]),
  }));
  const populated: Settings = {
    ...defaultSettings(),
    keybinds: { x: 'Mod+K' },
    plugins: {
      a: { enabled: true, settings: { k: 'v' } },
      b: { settings: {} },
      c: { enabled: false, settings: {} },
    },
    customCss: 'a {}',
  };
  golden('core', 'stores_tiers_split', [written(populated), written(defaultSettings())], (raw) => {
    const { config, private: priv } = splitSettings(load(raw));
    return written(mergeSettings(config, priv));
  });
});
