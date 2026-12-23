/**
 * Keeps the settings store and the config files (docs/agents/ENCRYPTION.md, "Two tiers") in step.
 *
 * - **Outside edits** (a dotfiles tool, HyDE's wallbash) arrive as snapshots from the port and
 *   apply live. A file that is bad keeps the last good values and raises a notice naming it.
 * - **UI edits** write the files, debounced. A write carries what the window last read of that
 *   file, and is refused if the file has changed since: the outside edit is then applied first and
 *   the fields the user changed are laid over it, so neither side is lost and nothing is half
 *   applied. A write is not reported back as an outside edit (the Rust side does not echo it, and
 *   what is compared here is the settings, not the text).
 * - The selected theme is a name in config.json. A theme file that is gone makes the *shown* theme
 *   Dusk, with a notice, but the name stays in the file, so the theme is back when its file is.
 *
 * Everything read from the files is untrusted: themes go through the import validation, CSS
 * through the sanitiser, config.json through the same field parsers as stored settings.
 */
import type { Cancel, Scheduler } from '@/core/lib';
import type { CustomThemeData, PluginEntry, Settings, SettingsStore } from '@/core/stores';
import {
  BUILTIN_THEMES,
  DEFAULT_THEME_ID,
  exportTheme,
  parseThemeJson,
  sanitizeUserCss,
} from '@/core/themes';
import {
  NO_EXTRA,
  parseConfigJson,
  serializeConfigJson,
  stable,
  type ConfigExtra,
  type ConfigSections,
} from './configFile';
import {
  CONFIG_REL,
  CSS_REL,
  themeRel,
  type ConfigFileEntry,
  type ConfigSnapshot,
  type ConfigTierPort,
} from './types';

export interface ConfigSyncOptions {
  settings: SettingsStore;
  port: ConfigTierPort;
  /** A dismissible notice (a toast) naming a file and what is wrong. */
  notify: (message: string) => void;
  scheduler: Scheduler;
  /** How long a burst of UI changes waits before it is written. */
  debounceMs?: number;
}

const MAX_ATTEMPTS = 4;

const entryKey = (e: ConfigFileEntry): string => `${e.raw ?? '\u0000absent'}\u0000${e.error ?? ''}`;
/** How long after the last file event a bad or missing file counts as really bad or missing. */
export const SETTLE_MS = 750;

const written = (text: string): ConfigFileEntry => ({ text, raw: text, error: null });

const enabledMap = (plugins: Settings['plugins']): Record<string, boolean> => {
  const out: Record<string, boolean> = {};
  for (const [id, entry] of Object.entries(plugins))
    if (entry.enabled !== undefined) out[id] = entry.enabled;
  return out;
};

const themeText = (t: CustomThemeData): string => exportTheme(t);

export class ConfigSync {
  private readonly store: SettingsStore;
  private readonly port: ConfigTierPort;
  private readonly notify: (message: string) => void;
  private readonly scheduler: Scheduler;
  private readonly debounceMs: number;

  /** What the files held when last read or written: the base of the next write. */
  private rawConfig: string | null = null;
  private rawCss: string | null = null;
  private rawThemes = new Map<string, string | null>();
  /** `entryKey` of the last entry looked at, so an unchanged file is skipped and a notice is once. */
  private seenConfig = '';
  private seenCss = '';
  private seenThemes = new Map<string, string>();

  /** The settings as the files have them. */
  private synced: ConfigSections;
  private syncedCss: string;
  private extra: ConfigExtra = NO_EXTRA;
  /** The theme each theme file gave. */
  private themeOfFile = new Map<string, CustomThemeData>();

  /** The theme config.json names; the store shows Dusk instead while that theme is missing. */
  private wantedThemeId: string;
  private lastStoreThemeId: string;
  private missingNoticed: string | null = null;

  private applying = false;
  private disposed = false;
  private timer: Cancel | null = null;
  private chain: Promise<void> = Promise.resolve();
  private saveFailureNoticed = false;
  private noticeByFile = new Map<string, string>();
  private unsubscribers: (() => void)[] = [];
  /** Notices for bad files, held back until writes settle. */
  private pendingNotices = new Map<string, string>();
  /** Theme files of the selected theme that vanished, their theme still kept. */
  private absentThemeFiles = new Set<string>();
  private settleTimer: Cancel | null = null;

  constructor(options: ConfigSyncOptions) {
    this.store = options.settings;
    this.port = options.port;
    this.notify = options.notify;
    this.scheduler = options.scheduler;
    this.debounceMs = options.debounceMs ?? 150;
    const s = this.store.getState();
    this.wantedThemeId = s.appearance.themeId;
    this.lastStoreThemeId = s.appearance.themeId;
    this.synced = this.view(s);
    this.syncedCss = s.customCss;
  }

  /** Applies what boot read, before anything reads the settings. */
  applyInitial(snapshot: ConfigSnapshot): void {
    this.ingest(snapshot);
  }

  /** Starts listening to the store and to outside changes. */
  async start(): Promise<void> {
    this.unsubscribers.push(
      this.store.subscribe((state, prev) => {
        this.onStoreChange(state, prev);
      }),
    );
    const off = await this.port.onChange((snapshot) => {
      if (!this.disposed) this.ingest(snapshot);
    });
    if (this.disposed) off();
    else this.unsubscribers.push(off);
    // A store that starts out different from the files (a migration that could not finish) is
    // written now instead of waiting for the next change.
    this.schedule();
  }

  /** Writes what is pending now and waits for it. */
  flush(): Promise<void> {
    if (this.disposed) return this.chain;
    this.timer?.();
    this.timer = null;
    return this.enqueue();
  }

  dispose(): void {
    this.disposed = true;
    this.timer?.();
    this.timer = null;
    this.settleTimer?.();
    this.settleTimer = null;
    for (const off of this.unsubscribers.splice(0)) off();
  }

  // ─── Outside → store ────────────────────────────────────────────────────

  /** Tells the user about a file once, until it reads fine again. */
  private notice(file: string, message: string): void {
    if (this.noticeByFile.get(file) === message) return;
    this.noticeByFile.set(file, message);
    this.notify(message);
  }

  /**
   * Applies the files in `snapshot` (any part of it) to the store. The store is set once, with
   * `applying` raised, so what comes in is never written back.
   */
  private ingest(snapshot: Partial<ConfigSnapshot>): void {
    const state = this.store.getState();
    const patch: Partial<Settings> = {};
    let appearance = state.appearance;
    let customThemes = state.customThemes;

    const config = snapshot.config;
    if (config) {
      this.rawConfig = config.raw;
      if (entryKey(config) !== this.seenConfig) {
        this.seenConfig = entryKey(config);
        if (config.error !== null) {
          this.deferNotice(
            CONFIG_REL,
            `${CONFIG_REL} ${config.error}. Snowdrop keeps its last good settings.`,
          );
        } else if (config.text !== null) {
          try {
            const parsed = parseConfigJson(config.text);
            this.noticeByFile.delete(CONFIG_REL);
            this.pendingNotices.delete(CONFIG_REL);
            for (const note of parsed.notes)
              this.notice(`${CONFIG_REL}:${note}`, `${CONFIG_REL}: ${note}`);
            this.extra = parsed.extra;
            this.wantedThemeId = parsed.data.appearance.themeId;
            appearance = { ...parsed.data.appearance, themeId: appearance.themeId };
            patch.notifications = parsed.data.notifications;
            patch.behaviour = parsed.data.behaviour;
            patch.keybinds = parsed.data.keybinds;
            patch.plugins = this.pluginsWithEnabled(state.plugins, parsed.data.pluginEnabled);
            this.synced = parsed.data;
          } catch (error) {
            const why = error instanceof Error ? error.message : 'could not be read';
            this.deferNotice(
              CONFIG_REL,
              `${CONFIG_REL} ${why}. Snowdrop keeps its last good settings.`,
            );
          }
        }
      }
    }

    const css = snapshot.css;
    if (css) {
      this.rawCss = css.raw;
      if (entryKey(css) !== this.seenCss) {
        this.seenCss = entryKey(css);
        if (css.error !== null) {
          this.deferNotice(CSS_REL, `${CSS_REL} ${css.error}. Snowdrop keeps its last good CSS.`);
        } else {
          this.noticeByFile.delete(CSS_REL);
          this.pendingNotices.delete(CSS_REL);
          const clean = css.text === null ? '' : sanitizeUserCss(css.text).css;
          this.syncedCss = clean;
          if (clean !== state.customCss) patch.customCss = clean;
        }
      }
    }

    if (snapshot.themes) customThemes = this.ingestThemes(snapshot.themes, customThemes, patch);

    // The selected theme: the one config.json names, or Dusk while its file is missing.
    const exists = (id: string): boolean =>
      BUILTIN_THEMES.some((t) => t.id === id) || customThemes.some((t) => t.id === id);
    // Not there (yet): what is showing stays until the files settle, so a tool that writes
    // config.json before the theme, or replaces the theme's file, never flashes Dusk.
    let target = this.wantedThemeId;
    if (exists(this.wantedThemeId)) this.missingNoticed = null;
    else {
      target = exists(appearance.themeId) ? appearance.themeId : DEFAULT_THEME_ID;
      this.armSettle();
    }
    if (appearance.themeId !== target) appearance = { ...appearance, themeId: target };
    if (stable(appearance) !== stable(state.appearance)) patch.appearance = appearance;
    this.lastStoreThemeId = appearance.themeId;

    if (Object.keys(patch).length > 0) this.applyToStore(patch);
  }

  private ingestThemes(
    files: Record<string, ConfigFileEntry>,
    current: CustomThemeData[],
    patch: Partial<Settings>,
  ): CustomThemeData[] {
    let themes = [...current];
    let changed = false;
    for (const file of [...new Set([...Object.keys(files), ...this.themeOfFile.keys()])].sort()) {
      const entry = files[file];
      const rel = themeRel(file);
      if (entry === undefined) {
        // The file is gone: so is its theme.
        this.rawThemes.delete(file);
        this.seenThemes.delete(file);
        this.noticeByFile.delete(rel);
        this.pendingNotices.delete(rel);
        const old = this.themeOfFile.get(file);
        if (old && old.id === this.wantedThemeId) {
          // The selected theme: a tool may be replacing its file (remove, then create). Keep it
          // painted until the files settle; only then is it gone.
          this.absentThemeFiles.add(file);
          this.armSettle();
        } else if (old) {
          this.themeOfFile.delete(file);
          themes = themes.filter((t) => t.id !== old.id);
          changed = true;
        }
        continue;
      }
      this.rawThemes.set(file, entry.raw);
      if (this.seenThemes.get(file) === entryKey(entry)) continue;
      this.seenThemes.set(file, entryKey(entry));
      if (entry.error !== null) {
        this.deferNotice(rel, `${rel} ${entry.error}. Snowdrop keeps the theme it had.`);
        continue;
      }
      if (entry.text === null) continue;
      const result = parseThemeJson(entry.text);
      if (!result.ok) {
        this.deferNotice(
          rel,
          `${rel}: ${result.errors.join(' ')} Snowdrop keeps the theme it had.`,
        );
        continue;
      }
      const clash = [...this.themeOfFile].find(([f, t]) => f !== file && t.id === result.theme.id);
      if (clash) {
        this.notice(
          rel,
          `${rel}: the theme id "${result.theme.id}" is already used by ${themeRel(clash[0])}.`,
        );
        continue;
      }
      this.noticeByFile.delete(rel);
      this.pendingNotices.delete(rel);
      this.absentThemeFiles.delete(file);
      const fresh = result.theme;
      const old = this.themeOfFile.get(file);
      this.themeOfFile.set(file, fresh);
      const at = themes.findIndex((t) => t.id === (old?.id ?? fresh.id));
      if (at === -1) themes.push(fresh);
      else themes[at] = fresh;
      themes = themes.filter((t) => t === fresh || t.id !== fresh.id);
      changed = true;
    }
    if (changed) patch.customThemes = themes;
    return changed ? themes : current;
  }

  /** A bad file is told about only if it is still bad once writes have settled. */
  private deferNotice(file: string, message: string): void {
    if (this.noticeByFile.get(file) === message) return;
    this.pendingNotices.set(file, message);
    this.armSettle();
  }

  private armSettle(): void {
    this.settleTimer?.();
    this.settleTimer = this.scheduler.setTimeout(() => {
      this.settleTimer = null;
      if (!this.disposed) this.settled();
    }, SETTLE_MS);
  }

  /** No file event for SETTLE_MS: what is still wrong is really wrong. */
  private settled(): void {
    for (const [file, message] of [...this.pendingNotices]) this.notice(file, message);
    this.pendingNotices.clear();
    const state = this.store.getState();
    let themes = state.customThemes;
    for (const file of this.absentThemeFiles) {
      const old = this.themeOfFile.get(file);
      this.themeOfFile.delete(file);
      if (old) themes = themes.filter((t) => t.id !== old.id);
    }
    this.absentThemeFiles.clear();
    const patch: Partial<Settings> = {};
    if (themes !== state.customThemes) patch.customThemes = themes;
    const exists = (id: string): boolean =>
      BUILTIN_THEMES.some((t) => t.id === id) || themes.some((t) => t.id === id);
    if (!exists(this.wantedThemeId)) {
      if (this.missingNoticed !== this.wantedThemeId) {
        this.missingNoticed = this.wantedThemeId;
        this.notify(
          `The theme "${this.wantedThemeId}" named in ${CONFIG_REL} is not available (its file is missing or invalid). Using Dusk.`,
        );
      }
      if (state.appearance.themeId !== DEFAULT_THEME_ID)
        patch.appearance = { ...state.appearance, themeId: DEFAULT_THEME_ID };
      this.lastStoreThemeId = DEFAULT_THEME_ID;
    }
    if (Object.keys(patch).length > 0) this.applyToStore(patch);
  }

  private pluginsWithEnabled(
    current: Settings['plugins'],
    enabled: Record<string, boolean>,
  ): Settings['plugins'] {
    const out: Record<string, PluginEntry> = {};
    for (const id of new Set([...Object.keys(current), ...Object.keys(enabled)])) {
      const settings = current[id]?.settings ?? {};
      const on = enabled[id];
      if (on === undefined && Object.keys(settings).length === 0) continue;
      out[id] = { ...(on === undefined ? {} : { enabled: on }), settings };
    }
    return out;
  }

  private applyToStore(patch: Partial<Settings>): void {
    this.applying = true;
    try {
      this.store.setState(patch);
    } finally {
      this.applying = false;
    }
  }

  // ─── Store → files ──────────────────────────────────────────────────────

  /** The config-file part of the settings, with the theme config.json names (not the one shown). */
  private view(s: Settings): ConfigSections {
    return {
      appearance: { ...s.appearance, themeId: this.wantedThemeId },
      notifications: s.notifications,
      behaviour: s.behaviour,
      keybinds: s.keybinds,
      pluginEnabled: enabledMap(s.plugins),
    };
  }

  private onStoreChange(state: Settings, prev: Settings): void {
    if (this.applying || this.disposed) return;
    if (state.appearance.themeId !== this.lastStoreThemeId) {
      // The user picked a theme.
      this.wantedThemeId = state.appearance.themeId;
      this.lastStoreThemeId = state.appearance.themeId;
    }
    if (
      state.appearance !== prev.appearance ||
      state.notifications !== prev.notifications ||
      state.behaviour !== prev.behaviour ||
      state.keybinds !== prev.keybinds ||
      state.plugins !== prev.plugins ||
      state.customCss !== prev.customCss ||
      state.customThemes !== prev.customThemes
    )
      this.schedule();
  }

  private pending(): { config: boolean; css: boolean; themes: boolean } {
    const s = this.store.getState();
    const onDisk = new Map([...this.themeOfFile.values()].map((t) => [t.id, themeText(t)]));
    const now = new Map(s.customThemes.map((t) => [t.id, themeText(t)]));
    return {
      config: stable(this.view(s)) !== stable(this.synced),
      css: s.customCss !== this.syncedCss,
      themes: onDisk.size !== now.size || [...now].some(([id, text]) => onDisk.get(id) !== text),
    };
  }

  private schedule(): void {
    if (this.disposed) return;
    const p = this.pending();
    if (!p.config && !p.css && !p.themes) return;
    this.timer?.();
    this.timer = this.scheduler.setTimeout(() => {
      this.timer = null;
      void this.enqueue();
    }, this.debounceMs);
  }

  private enqueue(): Promise<void> {
    this.chain = this.chain.then(() => this.pushPending());
    return this.chain;
  }

  private async pushPending(): Promise<void> {
    try {
      for (let attempt = 0; attempt < MAX_ATTEMPTS; attempt++) {
        const p = this.pending();
        if (!p.config && !p.css && !p.themes) break;
        let again = false;
        if (p.config) again = (await this.pushConfig()) || again;
        if (p.css) again = (await this.pushCss()) || again;
        if (p.themes) again = (await this.pushThemes()) || again;
        if (!again) break;
      }
      this.saveFailureNoticed = false;
    } catch (error) {
      if (this.saveFailureNoticed) return;
      this.saveFailureNoticed = true;
      const why = error instanceof Error ? error.message : 'unknown error';
      this.notify(
        `Snowdrop could not save its settings to the config folder (${why}). It will try again.`,
      );
    }
  }

  /** Writes config.json; true when it has to run again (an outside edit was merged in). */
  private async pushConfig(): Promise<boolean> {
    const view = this.view(this.store.getState());
    const text = serializeConfigJson(view, this.extra);
    const outcome = await this.port.write(CONFIG_REL, text, this.rawConfig);
    if (outcome.status === 'written') {
      this.rawConfig = text;
      this.seenConfig = entryKey(written(text));
      this.synced = view;
      this.noticeByFile.delete(CONFIG_REL);
      return false;
    }
    // Someone else changed it first: take their file, then lay the user's changed fields on top.
    const userChanged = changedFields(this.synced, view);
    this.seenConfig = '';
    this.ingest({ config: outcome.current });
    if (outcome.current.error === null && outcome.current.text !== null) {
      const merged = applyChangedFields(this.view(this.store.getState()), userChanged);
      this.wantedThemeId = merged.appearance.themeId;
      const exists =
        BUILTIN_THEMES.some((t) => t.id === merged.appearance.themeId) ||
        this.store.getState().customThemes.some((t) => t.id === merged.appearance.themeId);
      this.applyToStore({
        appearance: {
          ...merged.appearance,
          themeId: exists ? merged.appearance.themeId : DEFAULT_THEME_ID,
        },
        notifications: merged.notifications,
        behaviour: merged.behaviour,
        keybinds: merged.keybinds,
        plugins: this.pluginsWithEnabled(this.store.getState().plugins, merged.pluginEnabled),
      });
      this.lastStoreThemeId = this.store.getState().appearance.themeId;
    }
    // A bad or deleted file on disk is simply written over: the last writer wins.
    return true;
  }

  private async pushCss(): Promise<boolean> {
    const text = this.store.getState().customCss;
    const outcome = await this.port.write(CSS_REL, text, this.rawCss);
    if (outcome.status === 'written') {
      this.rawCss = text;
      this.seenCss = entryKey(written(text));
      this.syncedCss = text;
      return false;
    }
    // The user's CSS is the last writer: it goes over what is there now.
    this.rawCss = outcome.current.raw;
    return true;
  }

  private fileFor(theme: CustomThemeData): string {
    for (const [file, t] of this.themeOfFile) if (t.id === theme.id) return file;
    const plain = `${theme.id}.json`;
    return (this.rawThemes.get(plain) ?? null) === null ? plain : `${theme.id}-theme.json`;
  }

  private async pushThemes(): Promise<boolean> {
    let again = false;
    const now = new Map(this.store.getState().customThemes.map((t) => [t.id, t]));
    // Removed in the app: its file goes (a symlink is only unlinked).
    for (const [file, theme] of [...this.themeOfFile]) {
      if (now.has(theme.id)) continue;
      const outcome = await this.port.remove(themeRel(file), this.rawThemes.get(file) ?? null);
      if (outcome.status === 'written') {
        this.themeOfFile.delete(file);
        this.rawThemes.delete(file);
        this.seenThemes.delete(file);
      } else {
        this.rawThemes.set(file, outcome.current.raw);
        again = true;
      }
    }
    // Added or changed in the app.
    for (const theme of now.values()) {
      const file = this.fileFor(theme);
      const known = this.themeOfFile.get(file);
      if (known && themeText(known) === themeText(theme)) continue;
      const text = themeText(theme);
      const outcome = await this.port.write(themeRel(file), text, this.rawThemes.get(file) ?? null);
      if (outcome.status === 'written') {
        this.themeOfFile.set(file, theme);
        this.rawThemes.set(file, text);
        this.seenThemes.set(file, entryKey(written(text)));
      } else {
        this.rawThemes.set(file, outcome.current.raw);
        again = true;
      }
    }
    return again;
  }
}

interface Changed {
  appearance: Partial<ConfigSections['appearance']>;
  notifications: Partial<ConfigSections['notifications']>;
  behaviour: Partial<ConfigSections['behaviour']>;
  keybinds: Record<string, string | null>;
  pluginEnabled: Record<string, boolean | null>;
}

/** The fields of `b` that differ from `a`: what the user changed since the files were last read. */
function changedFields(a: ConfigSections, b: ConfigSections): Changed {
  const diff = <T extends object>(x: T, y: T): Partial<T> => {
    const out: Partial<T> = {};
    for (const k of Object.keys(y) as (keyof T)[]) if (stable(x[k]) !== stable(y[k])) out[k] = y[k];
    return out;
  };
  const record = <V>(x: Record<string, V>, y: Record<string, V>): Record<string, V | null> => {
    const out: Record<string, V | null> = {};
    for (const [k, v] of Object.entries(y)) if (stable(x[k]) !== stable(v)) out[k] = v;
    for (const k of Object.keys(x)) if (!(k in y)) out[k] = null;
    return out;
  };
  return {
    appearance: diff(a.appearance, b.appearance),
    notifications: diff(a.notifications, b.notifications),
    behaviour: diff(a.behaviour, b.behaviour),
    keybinds: record(a.keybinds, b.keybinds),
    pluginEnabled: record(a.pluginEnabled, b.pluginEnabled),
  };
}

function applyChangedFields(base: ConfigSections, c: Changed): ConfigSections {
  const overlay = <V>(
    into: Record<string, V>,
    changes: Record<string, V | null>,
  ): Record<string, V> => {
    const removed = new Set(
      Object.entries(changes)
        .filter(([, v]) => v === null)
        .map(([k]) => k),
    );
    const kept = Object.entries(into).filter(([k]) => !removed.has(k));
    const set = Object.entries(changes).filter((e): e is [string, V] => e[1] !== null);
    return Object.fromEntries([...kept, ...set]);
  };
  return {
    appearance: { ...base.appearance, ...c.appearance },
    notifications: { ...base.notifications, ...c.notifications },
    behaviour: { ...base.behaviour, ...c.behaviour },
    keybinds: overlay(base.keybinds, c.keybinds),
    pluginEnabled: overlay(base.pluginEnabled, c.pluginEnabled),
  };
}
