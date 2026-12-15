/**
 * User settings, persisted and versioned.
 *
 * Every section is parsed field-by-field against its defaults on load, so a
 * corrupted or partially-written value degrades to the default for *that
 * field* instead of resetting everything.
 */
import { createStore, type StoreApi } from 'zustand/vanilla';
import type { BackendKind, DesktopConnection } from '@/core/backend';
import { emptyRecord, isRecord, type VersionedSchema } from '@/core/persistence';
import { BUILTIN_THEMES, DEFAULT_THEME_ID } from '@/core/themes/builtin';
import { sanitizeUserCss } from '@/core/themes/sanitize';
import { ZOOM_MAX, ZOOM_MIN } from '@/core/themes/zoom';

/** 'tui' is the boxed-panes, monospace layout (PLAN: TUI layout). */
export type Shell = 'standard' | 'tui';
export type ReducedMotion = 'system' | 'on' | 'off';
export type NotificationMode = 'all' | 'mentions' | 'none';

export interface AppearanceSettings {
  themeId: string;
  /** Hex accent override, or null for the theme's own accent. */
  accent: string | null;
  /** 'tui' boxes every region with titled borders, monospace type and a status line. */
  shell: Shell;
  /**
   * 12–24 (px). The message text size; everything else (UI chrome, headers,
   * emoji, …) keeps scaling proportionally — the engine derives
   * `--snowdrop-font-scale` as `fontSize / 15` (`core/themes/engine.ts`).
   */
  fontSize: number;
  /** 0.67–2: the number the user sees (1 = "100%"); the page is scaled by it times 0.9 (core/themes/zoom.ts). */
  zoom: number;
  /** 0–1 */
  saturation: number;
  reducedMotion: ReducedMotion;
  /** Profile pictures beside messages, in both densities. */
  showAvatars: boolean;
  clock24h: boolean;
  /** Thicker, higher-contrast keyboard focus outline. */
  strongFocus: boolean;
  /** Larger rows and buttons for touch / motor accessibility. */
  largeTargets: boolean;
  /** Home lists direct messages and groups in separate sections, instead of one list. */
  splitHomeByType: boolean;
}

export interface NotificationSettings {
  enabled: boolean;
  mode: NotificationMode;
  sound: boolean;
  showPreview: boolean;
}

export interface BehaviourSettings {
  /** Enter sends, Shift+Enter inserts a newline (false swaps them). */
  enterToSend: boolean;
  sendTypingIndicators: boolean;
  sendReadReceipts: boolean;
  /**
   * Shows the delivered/read status mark on your own messages. Kept separate
   * from `sendReadReceipts`: receiving other people's receipts doesn't
   * depend on whether you send yours (Signal's own apps tie the two
   * together; Snowdrop doesn't — see Settings → Privacy). Off shows at most
   * "Delivered" (sent is implicit, like showing nothing); a failed send
   * still always shows.
   */
  showReadReceipts: boolean;
  /** Convert markdown to native Signal formatting on send. */
  markdown: boolean;
  /**
   * On by default. The desktop app fetches the page directly to build the
   * preview, so the site you're linking to sees your IP; recipients never
   * contact the site themselves.
   */
  linkPreviews: boolean;
  /**
   * Off by default: opening a conversation (switcher, notification, sidebar
   * next/previous, Vim J/K) puts keyboard focus on the message list instead
   * of the composer. On restores putting it straight in the composer.
   */
  focusComposerOnOpen: boolean;
  /**
   * Settings → Data & storage → Diagnostics: raises the app's own log floor
   * to Debug (desktop: `log_set_verbose`; the console sink always shows
   * every level regardless). Off by default — Debug lines are only useful
   * while actually diagnosing something.
   */
  verboseLogging: boolean;
  /**
   * Desktop only. On: the main window's close button hides it behind the
   * tray icon instead of quitting (`src-tauri/src/tray.rs` decides this per
   * close, since it also needs a tray to actually exist); the tray menu's
   * own "Quit Snowdrop" always quits regardless. Off, or no tray on this
   * platform/session: today's behaviour — closing always quits. Defaults to
   * on; harmless with no tray, since Rust only ever hides when one exists
   * (`tray::close_decision`) — Settings → Behaviour hides this toggle
   * itself in that case, but the stored value doesn't need to know why.
   */
  closeToTray: boolean;
}

export interface ConnectionSettings {
  /**
   * A registered backend kind (`app/backends.ts`), chosen on the welcome
   * screen; null until the user picks, or when the stored kind isn't
   * registered in this build.
   */
  backend: BackendKind | null;
  /**
   * Base URL the *browser* uses to reach signal-cli. The default is the
   * same-origin Vite proxy path (`/signal-cli` → SNOWDROP_SIGNAL_CLI_URL,
   * default http://127.0.0.1:8080), because the daemon sends no CORS headers
   * and pins the Host header. An absolute URL only works same-origin.
   */
  daemonUrl: string;
  /** signal-cli account (ACI or number) in multi-account mode; null = the only/first one. */
  account: string | null;
  /** Mock only: simulated activity. */
  mockLiveliness: boolean;
  /** Desktop app only: how it reaches signal-cli (the browser uses `daemonUrl`). */
  desktop: DesktopConnection;
}

export type { DesktopConnection };

export const DEFAULT_DESKTOP_CONNECTION: DesktopConnection = {
  mode: 'spawn',
  binaryPath: '',
  account: '',
  externalUrl: 'http://127.0.0.1:8080',
};

/** A user-imported theme (Settings → Themes). Validated on import and on load. */
export interface CustomThemeData {
  id: string;
  name: string;
  kind: 'dark' | 'light';
  tokens: Record<string, string>;
  css: string;
}

export interface PluginEntry {
  /** Absent until the user toggles the plugin, so the plugin's own default applies. */
  enabled?: boolean;
  settings: Record<string, unknown>;
}

export interface Settings {
  appearance: AppearanceSettings;
  notifications: NotificationSettings;
  behaviour: BehaviourSettings;
  connection: ConnectionSettings;
  /** commandId → keybind string (e.g. "Mod+K"); empty string = unbound. */
  keybinds: Record<string, string>;
  plugins: Record<string, PluginEntry>;
  /** Custom CSS (Settings → Custom CSS), applied last. */
  customCss: string;
  customThemes: CustomThemeData[];
}

/** Same-origin dev/preview proxy path to the daemon (see vite.config.ts). */
export const DEFAULT_DAEMON_URL = '/signal-cli';
/** v1's default, which a browser can't use directly (no CORS on the daemon). */
const LEGACY_DAEMON_URL = 'http://127.0.0.1:8080';

export function defaultSettings(): Settings {
  return {
    appearance: {
      themeId: 'dusk',
      accent: null,
      shell: 'standard',
      fontSize: 15,
      zoom: 1,
      saturation: 1,
      reducedMotion: 'system',
      showAvatars: true,
      clock24h: true,
      strongFocus: false,
      largeTargets: false,
      splitHomeByType: false,
    },
    notifications: { enabled: true, mode: 'all', sound: true, showPreview: true },
    behaviour: {
      enterToSend: true,
      sendTypingIndicators: true,
      sendReadReceipts: true,
      showReadReceipts: true,
      markdown: true,
      linkPreviews: true,
      focusComposerOnOpen: false,
      verboseLogging: false,
      closeToTray: true,
    },
    connection: {
      backend: null,
      daemonUrl: DEFAULT_DAEMON_URL,
      account: null,
      mockLiveliness: true,
      desktop: DEFAULT_DESKTOP_CONNECTION,
    },
    keybinds: {},
    plugins: {},
    customCss: '',
    customThemes: [],
  };
}

type SectionKey = 'appearance' | 'notifications' | 'behaviour' | 'connection';

export interface SettingsState extends Settings {
  update<K extends SectionKey>(section: K, patch: Partial<Settings[K]>): void;
  setKeybind(commandId: string, keybind: string | null): void;
  setPluginEnabled(pluginId: string, enabled: boolean): void;
  setPluginSetting(pluginId: string, key: string, value: unknown): void;
  /**
   * Drops the stored values of a plugin, so its schema defaults apply. `keep` names keys that stay
   * (a plugin's hidden state, such as "the intro was shown").
   */
  resetPluginSettings(pluginId: string, keep?: readonly string[]): void;
  setCustomCss(css: string): void;
  /** Adds or replaces (same id) a custom theme. */
  saveCustomTheme(theme: CustomThemeData): void;
  removeCustomTheme(id: string): void;
  /** Clears every keybind override. */
  resetKeybinds(): void;
  /**
   * Settings → Data & storage → Reset all settings: the look (theme, accent, layout, sizes) and
   * the customisations (keybinds, plugins, imported themes, Custom CSS) go back to their defaults.
   * Privacy and notification switches, the accessibility options (reduced motion, strong focus,
   * large targets) and the connection are kept: the row does not name them.
   */
  reset(): void;
}

export type SettingsStore = StoreApi<SettingsState>;

export function createSettingsStore(initial: Settings = defaultSettings()): SettingsStore {
  return createStore<SettingsState>()((set, get) => ({
    ...initial,

    update: (section, patch) => {
      set((s) => ({ [section]: { ...s[section], ...patch } }));
    },
    setKeybind: (commandId, keybind) => {
      set((s) => {
        const { [commandId]: _removed, ...rest } = s.keybinds;
        return { keybinds: keybind === null ? rest : { ...rest, [commandId]: keybind } };
      });
    },
    setPluginEnabled: (pluginId, enabled) => {
      const entry: PluginEntry = get().plugins[pluginId] ?? { settings: {} };
      set((s) => ({ plugins: { ...s.plugins, [pluginId]: { ...entry, enabled } } }));
    },
    setPluginSetting: (pluginId, key, value) => {
      const entry: PluginEntry = get().plugins[pluginId] ?? { settings: {} };
      set((s) => ({
        plugins: {
          ...s.plugins,
          [pluginId]: { ...entry, settings: { ...entry.settings, [key]: value } },
        },
      }));
    },
    resetPluginSettings: (pluginId, keep = []) => {
      const entry = get().plugins[pluginId];
      if (!entry) return;
      const kept = Object.fromEntries(
        Object.entries(entry.settings).filter(([k]) => keep.includes(k)),
      );
      if (Object.keys(kept).length === Object.keys(entry.settings).length) return;
      set((s) => ({ plugins: { ...s.plugins, [pluginId]: { ...entry, settings: kept } } }));
    },
    setCustomCss: (customCss) => {
      set({ customCss });
    },
    saveCustomTheme: (theme) => {
      set((s) => {
        const index = s.customThemes.findIndex((t) => t.id === theme.id);
        const customThemes = [...s.customThemes];
        if (index === -1) customThemes.push(theme);
        else customThemes[index] = theme;
        return { customThemes };
      });
    },
    removeCustomTheme: (id) => {
      set((s) => {
        const customThemes = s.customThemes.filter((t) => t.id !== id);
        // Falling back keeps the app themed if the active theme is removed.
        const appearance =
          s.appearance.themeId === id ? { ...s.appearance, themeId: 'dusk' } : s.appearance;
        return { customThemes, appearance };
      });
    },
    resetKeybinds: () => {
      set({ keybinds: {} });
    },
    reset: () => {
      const defaults = defaultSettings();
      set((s) => ({
        ...defaults,
        appearance: {
          ...defaults.appearance,
          reducedMotion: s.appearance.reducedMotion,
          strongFocus: s.appearance.strongFocus,
          largeTargets: s.appearance.largeTargets,
        },
        notifications: s.notifications,
        behaviour: s.behaviour,
        connection: s.connection,
      }));
    },
  }));
}

export const settingsSelectors = {
  appearance: (s: SettingsState) => s.appearance,
  notifications: (s: SettingsState) => s.notifications,
  behaviour: (s: SettingsState) => s.behaviour,
  connection: (s: SettingsState) => s.connection,
  keybinds: (s: SettingsState) => s.keybinds,
  plugins: (s: SettingsState) => s.plugins,
  customCss: (s: SettingsState) => s.customCss,
  customThemes: (s: SettingsState) => s.customThemes,
  clock24h: (s: SettingsState) => s.appearance.clock24h,
};

export function selectSettingsData(s: SettingsState): Settings {
  return {
    appearance: s.appearance,
    notifications: s.notifications,
    behaviour: s.behaviour,
    connection: s.connection,
    keybinds: s.keybinds,
    plugins: s.plugins,
    customCss: s.customCss,
    customThemes: s.customThemes,
  };
}

// ─── Parsing ──────────────────────────────────────────────────────────────

const num = (v: unknown, fallback: number, min: number, max: number): number =>
  typeof v === 'number' && Number.isFinite(v) ? Math.min(max, Math.max(min, v)) : fallback;
const bool = (v: unknown, fallback: boolean): boolean => (typeof v === 'boolean' ? v : fallback);
const str = (v: unknown, fallback: string): string => (typeof v === 'string' ? v : fallback);
const oneOf = <T extends string>(v: unknown, options: readonly T[], fallback: T): T =>
  typeof v === 'string' && (options as readonly string[]).includes(v) ? (v as T) : fallback;
const HEX = /^#[0-9a-f]{6}$/iu;

/** Syntax of a backend kind; which kinds exist is the backend registry's business. */
const BACKEND_KIND = /^[a-z][a-z0-9-]{0,31}$/u;

export interface SettingsParseOptions {
  /** Whether a stored backend kind is registered; unknown kinds parse as null. */
  isBackendKind?: (kind: string) => boolean;
}

const THEME_ID_SYNTAX = /^[a-z0-9][a-z0-9-]{0,47}$/u;

/**
 * The appearance section, field by field. `themeId` is only checked for its syntax here (a theme
 * that is not known is the caller's business: `parseSettings` knows the custom themes, the config
 * tier knows the theme files).
 */
export function parseAppearance(a: Record<string, unknown>): AppearanceSettings {
  const d = defaultSettings().appearance;
  return {
    themeId:
      typeof a.themeId === 'string' && THEME_ID_SYNTAX.test(a.themeId) ? a.themeId : d.themeId,
    accent: typeof a.accent === 'string' && HEX.test(a.accent) ? a.accent : null,
    shell: oneOf(a.shell, ['standard', 'tui'], d.shell),
    fontSize: Math.round(num(a.fontSize, d.fontSize, 12, 24)),
    zoom: num(a.zoom, d.zoom, ZOOM_MIN, ZOOM_MAX),
    saturation: num(a.saturation, d.saturation, 0, 1),
    reducedMotion: oneOf(a.reducedMotion, ['system', 'on', 'off'], d.reducedMotion),
    // `showAvatarsInCompact` (the old key, compact mode only) carries over when it was a boolean:
    // an explicit off stays off now that the default is on.
    showAvatars: bool(a.showAvatars, bool(a.showAvatarsInCompact, d.showAvatars)),
    clock24h: bool(a.clock24h, d.clock24h),
    strongFocus: bool(a.strongFocus, d.strongFocus),
    largeTargets: bool(a.largeTargets, d.largeTargets),
    splitHomeByType: bool(a.splitHomeByType, d.splitHomeByType),
  };
}

export function parseNotifications(n: Record<string, unknown>): NotificationSettings {
  const d = defaultSettings().notifications;
  return {
    enabled: bool(n.enabled, d.enabled),
    mode: oneOf(n.mode, ['all', 'mentions', 'none'], d.mode),
    sound: bool(n.sound, d.sound),
    showPreview: bool(n.showPreview, d.showPreview),
  };
}

export function parseBehaviour(b: Record<string, unknown>): BehaviourSettings {
  const d = defaultSettings().behaviour;
  return {
    enterToSend: bool(b.enterToSend, d.enterToSend),
    sendTypingIndicators: bool(b.sendTypingIndicators, d.sendTypingIndicators),
    sendReadReceipts: bool(b.sendReadReceipts, d.sendReadReceipts),
    showReadReceipts: bool(b.showReadReceipts, d.showReadReceipts),
    markdown: bool(b.markdown, d.markdown),
    linkPreviews: bool(b.linkPreviews, d.linkPreviews),
    focusComposerOnOpen: bool(b.focusComposerOnOpen, d.focusComposerOnOpen),
    verboseLogging: bool(b.verboseLogging, d.verboseLogging),
    closeToTray: bool(b.closeToTray, d.closeToTray),
  };
}

/** commandId → keybind string; anything else in the record is dropped. */
export function parseKeybinds(value: unknown): Record<string, string> {
  const keybinds = emptyRecord<string>();
  if (isRecord(value)) {
    for (const [id, kb] of Object.entries(value)) if (typeof kb === 'string') keybinds[id] = kb;
  }
  return { ...keybinds };
}

export function parseSettings(data: unknown, options: SettingsParseOptions = {}): Settings {
  const d = defaultSettings();
  const root = isRecord(data) ? data : {};
  const a = isRecord(root.appearance) ? root.appearance : {};
  const n = isRecord(root.notifications) ? root.notifications : {};
  const b = isRecord(root.behaviour) ? root.behaviour : {};
  const c = isRecord(root.connection) ? root.connection : {};

  // Keys come from storage: `emptyRecord` keeps ids like `constructor` safe under a frozen prototype.
  const plugins = emptyRecord<PluginEntry>();
  if (isRecord(root.plugins)) {
    for (const [id, entry] of Object.entries(root.plugins)) {
      if (!isRecord(entry)) continue;
      plugins[id] = {
        ...(typeof entry.enabled === 'boolean' ? { enabled: entry.enabled } : {}),
        settings: isRecord(entry.settings) ? { ...entry.settings } : {},
      };
    }
  }
  const keybinds = parseKeybinds(root.keybinds);

  // Stored CSS is untrusted too (an older version, or edited outside the app): it passes the same
  // remote-reference guard as at import and edit.
  const customThemes = Array.isArray(root.customThemes)
    ? root.customThemes
        .map(parseCustomTheme)
        .filter((t): t is CustomThemeData => t !== null)
        .map((t) => ({ ...t, css: sanitizeUserCss(t.css).css }))
    : [];
  // A theme that no longer exists (removed, or never imported here) is the default, so the
  // Themes page shows the default as the selected card and not only paints it.
  const storedThemeId = str(a.themeId, d.appearance.themeId);
  const themeId = [...BUILTIN_THEMES, ...customThemes].some((t) => t.id === storedThemeId)
    ? storedThemeId
    : DEFAULT_THEME_ID;

  return {
    appearance: { ...parseAppearance(a), themeId },
    notifications: parseNotifications(n),
    behaviour: parseBehaviour(b),
    connection: {
      backend:
        typeof c.backend === 'string' &&
        BACKEND_KIND.test(c.backend) &&
        (options.isBackendKind?.(c.backend) ?? true)
          ? c.backend
          : null,
      daemonUrl:
        typeof c.daemonUrl === 'string' && c.daemonUrl.trim()
          ? c.daemonUrl.trim()
          : d.connection.daemonUrl,
      account: typeof c.account === 'string' && c.account ? c.account : null,
      mockLiveliness: bool(c.mockLiveliness, d.connection.mockLiveliness),
      desktop: parseDesktopConnection(c.desktop),
    },
    keybinds,
    plugins: { ...plugins },
    customCss: sanitizeUserCss(str(root.customCss, d.customCss)).css,
    customThemes,
  };
}

/** Shape and length only; the Rust side validates paths, accounts and URLs before use. */
function parseDesktopConnection(value: unknown): DesktopConnection {
  const d = DEFAULT_DESKTOP_CONNECTION;
  if (!isRecord(value)) return d;
  const text = (v: unknown, fallback: string) =>
    typeof v === 'string' && v.length <= 4096 ? v : fallback;
  return {
    mode: value.mode === 'external' ? 'external' : 'spawn',
    binaryPath: text(value.binaryPath, d.binaryPath),
    account: text(value.account, d.account),
    externalUrl: text(value.externalUrl, d.externalUrl).trim() || d.externalUrl,
  };
}

const THEME_ID = /^[a-z0-9][a-z0-9-]{0,47}$/u;

/** Structural check only; token names/values are validated by the theme engine on import. */
function parseCustomTheme(value: unknown): CustomThemeData | null {
  if (!isRecord(value) || typeof value.id !== 'string' || !THEME_ID.test(value.id)) return null;
  if (typeof value.name !== 'string' || !value.name.trim()) return null;
  const tokens = emptyRecord<string>();
  if (isRecord(value.tokens))
    for (const [k, v] of Object.entries(value.tokens)) if (typeof v === 'string') tokens[k] = v;
  return {
    id: value.id,
    name: value.name.trim().slice(0, 40),
    kind: value.kind === 'light' ? 'light' : 'dark',
    tokens: { ...tokens },
    css: typeof value.css === 'string' ? value.css : '',
  };
}

/**
 * The persisted settings schema. The composition root passes the backend
 * registry's `has` so a kind this build doesn't know falls back to the
 * welcome screen; `settingsSchema` (no registry) accepts any well-formed kind.
 */
export function createSettingsSchema(
  options: SettingsParseOptions = {},
): VersionedSchema<Settings> {
  return {
    ...settingsSchema,
    parse: (data) => parseSettings(data, options),
  };
}

export const settingsSchema: VersionedSchema<Settings> = {
  key: 'snowdrop.settings',
  version: 5,
  migrations: {
    // v2 (P5): `connection.account`; the untouched v1 default daemon URL moves
    // to the same-origin proxy path (a custom URL is kept as the user set it).
    2: (data) => {
      if (!isRecord(data) || !isRecord(data.connection)) return data;
      const connection: Record<string, unknown> = { ...data.connection, account: null };
      if (connection.daemonUrl === LEGACY_DAEMON_URL) connection.daemonUrl = DEFAULT_DAEMON_URL;
      return { ...data, connection };
    },
    // v3 (P4 review): QuickCSS is now "Custom CSS" (`customCss`), and the
    // Silent Typing plugin became the Privacy switch: an enabled plugin turns
    // `behaviour.sendTypingIndicators` off.
    3: (data) => {
      if (!isRecord(data)) return data;
      const out: Record<string, unknown> = { ...data };
      if ('quickCss' in out) {
        out.customCss = out.quickCss;
        delete out.quickCss;
      }
      if (isRecord(out.plugins) && isRecord(out.plugins['silent-typing'])) {
        const { 'silent-typing': silent, ...plugins } = out.plugins;
        if (isRecord(silent) && silent.enabled === true) {
          const behaviour = isRecord(out.behaviour) ? out.behaviour : {};
          out.behaviour = { ...behaviour, sendTypingIndicators: false };
        }
        out.plugins = plugins;
      }
      return out;
    },
    // v4: link previews are now on by default — there was no UI toggle for
    // it until the link-previews feature shipped, so a stored `false` only
    // ever reflects the old default, never a deliberate choice.
    4: (data) => {
      if (!isRecord(data)) return data;
      const behaviour = isRecord(data.behaviour) ? data.behaviour : {};
      return { ...data, behaviour: { ...behaviour, linkPreviews: true } };
    },
    // v5: Appearance → Text size is now a pixel font size (`fontSize`,
    // 12–20) instead of a percentage scale (`fontScale`, 0.875–1.25).
    // `--snowdrop-font-scale` is now derived by the theme engine as
    // `fontSize / 15` instead of being stored directly.
    5: (data) => {
      if (!isRecord(data) || !isRecord(data.appearance)) return data;
      const { fontScale, ...appearance } = data.appearance;
      const scale = typeof fontScale === 'number' && Number.isFinite(fontScale) ? fontScale : 1;
      const fontSize = Math.min(20, Math.max(12, Math.round(15 * scale)));
      return { ...data, appearance: { ...appearance, fontSize } };
    },
  },
  defaults: defaultSettings,
  parse: (data) => parseSettings(data),
};
