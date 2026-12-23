/**
 * The window's view of the plain config tier (src-tauri/src/configdir.rs; docs/agents/ENCRYPTION.md,
 * "Two tiers"). A port, so the Tauri adapter, an in-memory double (tests) and the journey bridge
 * all fit. The logic that uses it lives in src/app/configTier.
 */

/** One file, as the Rust side reports it. */
export interface ConfigFileEntry {
  /** What to use: the file's text, or while the file is bad the last good text; null = absent. */
  text: string | null;
  /** What is on disk right now: the `base` of the next write. */
  raw: string | null;
  /** Why the file is bad, if it is. */
  error: string | null;
}

export interface ConfigSnapshot {
  config: ConfigFileEntry;
  css: ConfigFileEntry;
  /** Theme files by file name (`wallbash.json`). */
  themes: Record<string, ConfigFileEntry>;
}

export type WriteOutcome =
  | { status: 'written' }
  /** The file changed since the window read it; nothing was written. */
  | { status: 'conflict'; current: ConfigFileEntry };

export interface ConfigTierPort {
  read(): Promise<ConfigSnapshot>;
  /** `base` is the file's `raw` as the window last saw it (null = it did not exist). */
  write(rel: string, text: string, base: string | null): Promise<WriteOutcome>;
  remove(rel: string, base: string | null): Promise<WriteOutcome>;
  /** Changes made by anyone but this window. Resolves with the unsubscribe. */
  onChange(handler: (snapshot: ConfigSnapshot) => void): Promise<() => void>;
}

export const CONFIG_REL = 'config.json';
export const CSS_REL = 'custom.css';
export const themeRel = (file: string): string => `themes/${file}`;

export const ABSENT: ConfigFileEntry = { text: null, raw: null, error: null };
export const emptySnapshot = (): ConfigSnapshot => ({
  config: ABSENT,
  css: ABSENT,
  themes: {},
});
