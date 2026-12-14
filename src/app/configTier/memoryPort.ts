/**
 * An in-memory config tier that behaves like src-tauri/src/configdir.rs: a write is refused when
 * the file is no longer the `base` the caller read, a bad JSON file keeps its last good text, and
 * the window's own writes are not reported back. Used by the tests and by the journey driver.
 */
import {
  ABSENT,
  CONFIG_REL,
  CSS_REL,
  type ConfigFileEntry,
  type ConfigSnapshot,
  type ConfigTierPort,
  type WriteOutcome,
} from './types';

export interface MemoryConfigTier extends ConfigTierPort {
  /** The raw files, by relative name (`config.json`, `themes/a.json`, `custom.css`). */
  readonly files: Map<string, string>;
  /** Every write and remove the window made, in order. */
  readonly calls: { op: 'write' | 'remove'; rel: string }[];
  /** Someone else changed a file (null deletes it); the change is reported like the watcher's. */
  outside(rel: string, text: string | null): void;
  /** Several files changed together; reported as one snapshot. */
  outsideMany(changes: readonly (readonly [string, string | null])[]): void;
  /** Listeners attached by `onChange`. */
  listenerCount(): number;
}

const isJsonObject = (text: string): boolean => {
  try {
    const v: unknown = JSON.parse(text);
    return typeof v === 'object' && v !== null && !Array.isArray(v);
  } catch {
    return false;
  }
};

export function createMemoryConfigTier(initial: Record<string, string> = {}): MemoryConfigTier {
  const files = new Map(Object.entries(initial));
  const lastGood = new Map<string, string>();
  const listeners = new Set<(s: ConfigSnapshot) => void>();
  const calls: MemoryConfigTier['calls'] = [];

  const entry = (rel: string): ConfigFileEntry | null => {
    const raw = files.get(rel);
    if (raw === undefined) return null;
    if (rel === CSS_REL || isJsonObject(raw)) {
      lastGood.set(rel, raw);
      return { text: raw, raw, error: null };
    }
    return { text: lastGood.get(rel) ?? null, raw, error: 'is not valid JSON' };
  };
  const snapshot = (): ConfigSnapshot => {
    const themes: Record<string, ConfigFileEntry> = {};
    for (const rel of [...files.keys()].sort()) {
      if (rel.startsWith('themes/')) themes[rel.slice('themes/'.length)] = entry(rel) ?? ABSENT;
    }
    return { config: entry(CONFIG_REL) ?? ABSENT, css: entry(CSS_REL) ?? ABSENT, themes };
  };
  const guard = (rel: string, base: string | null): WriteOutcome | null => {
    const raw = files.get(rel) ?? null;
    if (raw === base) return null;
    return { status: 'conflict', current: entry(rel) ?? ABSENT };
  };

  const outsideMany = (changes: readonly (readonly [string, string | null])[]): void => {
    for (const [rel, text] of changes) {
      if (text === null) files.delete(rel);
      else files.set(rel, text);
    }
    // One event for the lot, like the Rust watcher's: a snapshot always holds every file.
    const s = snapshot();
    for (const l of [...listeners]) l(s);
  };

  return {
    files,
    calls,
    read: () => Promise.resolve(snapshot()),
    write: (rel, text, base) => {
      calls.push({ op: 'write', rel });
      const conflict = guard(rel, base);
      if (conflict) return Promise.resolve(conflict);
      files.set(rel, text);
      lastGood.set(rel, text);
      return Promise.resolve({ status: 'written' });
    },
    remove: (rel, base) => {
      calls.push({ op: 'remove', rel });
      const conflict = guard(rel, base);
      if (conflict) return Promise.resolve(conflict);
      files.delete(rel);
      return Promise.resolve({ status: 'written' });
    },
    onChange: (handler) => {
      listeners.add(handler);
      return Promise.resolve(() => {
        listeners.delete(handler);
      });
    },
    outside: (rel, text) => {
      outsideMany([[rel, text]]);
    },
    outsideMany,
    listenerCount: () => listeners.size,
  };
}
