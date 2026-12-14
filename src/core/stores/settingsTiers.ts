/**
 * Which tier every persisted setting lives in (docs/ENCRYPTION.md, "Two tiers").
 *
 * - **config**: plain files under `$XDG_CONFIG_HOME/snowdrop/`, watched live, so a dotfiles repo or
 *   a theming tool (HyDE's wallbash) can set Snowdrop's look. Only for a value that cannot name or
 *   reveal a person, a conversation or a message.
 * - **private**: the encrypted store, as before.
 *
 * Unknown means private. One entry per leaf of the settings schema, each with its reason; a test
 * fails when a key has no entry (or an entry has no key), and when a config entry's shape can hold
 * a conversation id, a number, a UUID or message text. Splitting a mixed key (the plugins record
 * holds both an on/off flag and the plugin's own free-form settings) beats guessing for the whole
 * key.
 */
import type { PluginEntry, Settings } from './settings';

export type Tier = 'config' | 'private';

/** What a value is, by its type: the test below asks whether it can hold identifying data. */
export type SettingShape =
  | 'boolean'
  | 'enum'
  | 'number'
  | 'hex-colour'
  | 'theme-id'
  | 'css'
  | 'keybind-map'
  | 'theme-set'
  | 'text'
  | 'account'
  | 'url'
  | 'path'
  | 'plugin-settings'
  | 'id-map';

/**
 * Whether a value of this shape could hold a conversation id, a phone number, a UUID or message
 * text. Booleans, enumerations, bounded numbers and hex colours cannot. A theme id names a theme
 * the app already has (a built-in or a theme file); CSS is the user's own sanitised stylesheet; a
 * keybind map is keyed by command ids and holds key chords; a theme set is token values.
 */
export const CAN_HOLD_IDENTIFYING_DATA: Record<SettingShape, boolean> = {
  boolean: false,
  enum: false,
  number: false,
  'hex-colour': false,
  'theme-id': false,
  css: false,
  'keybind-map': false,
  'theme-set': false,
  text: true,
  account: true,
  url: true,
  path: true,
  'plugin-settings': true,
  'id-map': true,
};

export interface TierEntry {
  /** Dotted path in `Settings`; `*` stands for a key that is data (a plugin id). */
  path: string;
  tier: Tier;
  shape: SettingShape;
  /** One line: why this tier. */
  reason: string;
}

const config = (path: string, shape: SettingShape, reason: string): TierEntry => ({
  path,
  tier: 'config',
  shape,
  reason,
});
const priv = (path: string, shape: SettingShape, reason: string): TierEntry => ({
  path,
  tier: 'private',
  shape,
  reason,
});

export const SETTINGS_TIERS: readonly TierEntry[] = [
  // Appearance: how Snowdrop looks, never who it talks to.
  config(
    'appearance.themeId',
    'theme-id',
    'Names a built-in or file theme, a look and not a person.',
  ),
  config(
    'appearance.accent',
    'hex-colour',
    'A colour: six hex digits cannot hold a name or a message.',
  ),
  config('appearance.density', 'enum', 'One of two layout densities.'),
  config('appearance.shell', 'enum', 'Standard or boxed TUI layout, a fixed choice.'),
  config('appearance.fontSize', 'number', 'A clamped pixel size for message text.'),
  config('appearance.zoom', 'number', 'A clamped zoom factor for the whole window.'),
  config('appearance.saturation', 'number', 'A clamped colour saturation between 0 and 1.'),
  config('appearance.reducedMotion', 'enum', 'System, on or off: an accessibility choice only.'),
  config(
    'appearance.showAvatarsInCompact',
    'boolean',
    'A layout toggle with no content of its own.',
  ),
  config('appearance.clock24h', 'boolean', 'A time-format toggle.'),
  config('appearance.strongFocus', 'boolean', 'An accessibility toggle for the focus outline.'),
  config('appearance.largeTargets', 'boolean', 'An accessibility toggle for larger hit targets.'),
  config('appearance.splitHomeByType', 'boolean', 'A list-layout toggle for Home; names no chat.'),

  // Notifications: the global preferences only (per-chat mute lives in the private local store).
  config('notifications.enabled', 'boolean', 'The global switch for desktop notifications.'),
  config('notifications.mode', 'enum', 'All, mentions or none, for every chat alike.'),
  config('notifications.sound', 'boolean', 'The global notification sound toggle.'),
  config(
    'notifications.showPreview',
    'boolean',
    'Whether a notification shows the message text; the setting holds no text.',
  ),

  // Behaviour: switches.
  config('behaviour.enterToSend', 'boolean', 'Keyboard behaviour of the composer.'),
  config(
    'behaviour.sendTypingIndicators',
    'boolean',
    'Whether typing indicators are sent; the value is only on or off.',
  ),
  config(
    'behaviour.sendReadReceipts',
    'boolean',
    'Whether read receipts are sent; the value is only on or off.',
  ),
  config('behaviour.showReadReceipts', 'boolean', 'A display switch for delivery marks.'),
  config('behaviour.markdown', 'boolean', 'Whether markdown becomes native formatting on send.'),
  config('behaviour.linkPreviews', 'boolean', 'The link-preview switch.'),
  config(
    'behaviour.focusComposerOnOpen',
    'boolean',
    'Where keyboard focus lands on opening a chat.',
  ),
  config('behaviour.verboseLogging', 'boolean', 'The log-level switch.'),
  config(
    'behaviour.closeToTray',
    'boolean',
    'Whether closing the window keeps running in the tray.',
  ),

  // Connection: where data is scoped and what program runs; kept together and private.
  priv(
    'connection.backend',
    'enum',
    'Picks the account scope the private stores live under; not worth splitting from its group.',
  ),
  priv(
    'connection.daemonUrl',
    'url',
    'A URL: free text that can carry a host, credentials or an account in its path.',
  ),
  priv('connection.account', 'account', 'The signal-cli account: a phone number or an ACI.'),
  priv(
    'connection.mockLiveliness',
    'boolean',
    'Demo-only toggle; stays with the connection group it belongs to.',
  ),
  priv(
    'connection.desktop.mode',
    'enum',
    'Spawn or external; decides which program runs, so an outside file may not set it.',
  ),
  priv(
    'connection.desktop.binaryPath',
    'path',
    'A path to a program Snowdrop will run: never settable from a plain file.',
  ),
  priv('connection.desktop.account', 'account', 'The account number given to signal-cli with -a.'),
  priv(
    'connection.desktop.externalUrl',
    'url',
    'The URL of the daemon Snowdrop talks to; free text.',
  ),

  // Keybinds, plugins, custom CSS and themes.
  config('keybinds', 'keybind-map', 'Command ids (fixed by the app) mapped to key chords.'),
  config(
    'plugins.*.enabled',
    'boolean',
    'A plugin id (fixed by the installed plugins) and an on/off flag.',
  ),
  priv(
    'plugins.*.settings',
    'plugin-settings',
    'A plugin’s own free-form values: Keyword Alerts holds the words you watch for, another could hold a contact.',
  ),
  config(
    'customCss',
    'css',
    'The user’s own stylesheet, passed through the sanitiser (no remote imports or urls).',
  ),
  config(
    'customThemes',
    'theme-set',
    'Imported themes: a name, a kind, colour tokens and sanitised CSS.',
  ),
];

const byPath = new Map(SETTINGS_TIERS.map((e) => [e.path, e]));

/** The tier of a settings path; anything not listed is private. */
export function tierOf(path: string): Tier {
  const normal = path.replace(/^plugins\.[^.*]+\./u, 'plugins.*.');
  return byPath.get(normal)?.tier ?? 'private';
}

/**
 * The other persisted Snowdrop data, which is not part of the settings schema. All of it is
 * private: it holds drafts, notes, per-chat state and message traces. The plaintext appearance
 * mirror is the one exception to "encrypted" and stays as it was.
 */
export const PERSISTED_DATA_TIERS: readonly { key: string; tier: Tier; reason: string }[] = [
  {
    key: 'snowdrop.spaces',
    tier: 'private',
    reason: 'Spaces and folders group named conversations.',
  },
  {
    key: 'snowdrop.local',
    tier: 'private',
    reason: 'Drafts, per-chat pins and mutes, contact notes and pronouns.',
  },
  {
    key: 'snowdrop.sentMarkers',
    tier: 'private',
    reason: 'Which sends reached which conversation.',
  },
  {
    key: 'snowdrop.historyImport',
    tier: 'private',
    reason: 'Progress of importing a conversation archive.',
  },
  {
    key: 'snowdrop.deleted',
    tier: 'private',
    reason: 'Ids of messages the user deleted for themselves.',
  },
  {
    key: 'snowdrop.pendingHistoryClear',
    tier: 'private',
    reason: 'A flag set while a sign-out cleanup is owed.',
  },
  {
    key: 'snowdrop.appearance.boot',
    tier: 'config',
    reason:
      'Only { themeId, density, shell }, the plaintext mirror for the browser build’s unlock screens.',
  },
];

// ─── Splitting ────────────────────────────────────────────────────────────

/** The config-tier part of the settings: what config.json, custom.css and themes/ hold. */
export interface ConfigData {
  appearance: Settings['appearance'];
  notifications: Settings['notifications'];
  behaviour: Settings['behaviour'];
  keybinds: Record<string, string>;
  /** Plugin id → on/off, for the plugins the user has toggled. */
  pluginEnabled: Record<string, boolean>;
  customCss: string;
  customThemes: Settings['customThemes'];
}

/** The private-tier part: what stays in the encrypted store. */
export interface PrivateData {
  connection: Settings['connection'];
  /** Plugin id → the plugin's own settings. */
  pluginSettings: Record<string, Record<string, unknown>>;
}

export function splitSettings(s: Settings): { config: ConfigData; private: PrivateData } {
  const pluginEnabled: Record<string, boolean> = {};
  const pluginSettings: Record<string, Record<string, unknown>> = {};
  for (const [id, entry] of Object.entries(s.plugins)) {
    if (entry.enabled !== undefined) pluginEnabled[id] = entry.enabled;
    pluginSettings[id] = entry.settings;
  }
  return {
    config: {
      appearance: s.appearance,
      notifications: s.notifications,
      behaviour: s.behaviour,
      keybinds: s.keybinds,
      pluginEnabled,
      customCss: s.customCss,
      customThemes: s.customThemes,
    },
    private: { connection: s.connection, pluginSettings },
  };
}

export function mergeSettings(config: ConfigData, priv: PrivateData): Settings {
  const plugins: Record<string, PluginEntry> = {};
  const ids = new Set([...Object.keys(config.pluginEnabled), ...Object.keys(priv.pluginSettings)]);
  for (const id of ids) {
    const enabled = config.pluginEnabled[id];
    plugins[id] = {
      ...(enabled === undefined ? {} : { enabled }),
      settings: priv.pluginSettings[id] ?? {},
    };
  }
  return {
    appearance: config.appearance,
    notifications: config.notifications,
    behaviour: config.behaviour,
    connection: priv.connection,
    keybinds: config.keybinds,
    plugins,
    customCss: config.customCss,
    customThemes: config.customThemes,
  };
}

/**
 * What the encrypted store holds when the config tier is in use: the connection and each plugin's
 * own settings, in the shape `parseSettings` already reads (the config keys are simply absent and
 * parse to their defaults, then the files overlay them).
 */
export interface PrivateSettingsData {
  connection: Settings['connection'];
  plugins: Record<string, { settings: Record<string, unknown> }>;
}

export function selectPrivateSettingsData(s: {
  connection: Settings['connection'];
  plugins: Settings['plugins'];
}): PrivateSettingsData {
  const plugins: PrivateSettingsData['plugins'] = {};
  for (const [id, entry] of Object.entries(s.plugins)) {
    if (Object.keys(entry.settings).length > 0) plugins[id] = { settings: entry.settings };
  }
  return { connection: s.connection, plugins };
}
