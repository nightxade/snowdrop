import { useCallback, useSyncExternalStore } from 'react';
import { useSnowdrop } from '@/ui/hooks';

/**
 * Unsaved edits on the Settings pages that commit explicitly (Profile, Connection). They live
 * here, outside the page, so that leaving the page, searching, or closing Settings never loses
 * them (DECISIONS T20): they stay until saved or discarded. One store per app, so tests and
 * windows never share drafts.
 */
class Drafts {
  private readonly values = new Map<string, unknown>();
  private readonly listeners = new Set<() => void>();
  private version = 0;
  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => {
      this.listeners.delete(fn);
    };
  };
  snapshot = (): number => this.version;
  has(key: string): boolean {
    return this.values.has(key);
  }
  get(key: string): unknown {
    return this.values.get(key);
  }
  set(key: string, value: unknown): void {
    this.values.set(key, value);
    this.changed();
  }
  clear(keys: readonly string[]): void {
    let any = false;
    for (const key of keys) any = this.values.delete(key) || any;
    if (any) this.changed();
  }
  private changed(): void {
    this.version++;
    for (const fn of [...this.listeners]) fn();
  }
}

const stores = new WeakMap<object, Drafts>();

function draftsFor(app: object): Drafts {
  let drafts = stores.get(app);
  if (!drafts) {
    drafts = new Drafts();
    stores.set(app, drafts);
  }
  return drafts;
}

/**
 * A value kept across the page unmounting: `initial` until something is set. `reset` puts every
 * given key back to its initial value (that is what Discard does).
 */
export function useSettingsDraft<T>(
  key: string,
  initial: T,
): [value: T, set: (next: T | ((previous: T) => T)) => void] {
  const app = useSnowdrop();
  const drafts = draftsFor(app);
  useSyncExternalStore(drafts.subscribe, drafts.snapshot);
  const value = drafts.has(key) ? (drafts.get(key) as T) : initial;
  const set = useCallback(
    (next: T | ((previous: T) => T)) => {
      const current = drafts.has(key) ? (drafts.get(key) as T) : initial;
      drafts.set(key, typeof next === 'function' ? (next as (p: T) => T)(current) : next);
    },
    // `initial` is only read when nothing was set yet.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [drafts, key],
  );
  return [value, set];
}

/** Forgets the drafts under these keys: their pages show what is saved again. */
export function useDiscardDrafts(keys: readonly string[]): () => void {
  const app = useSnowdrop();
  const drafts = draftsFor(app);
  const joined = keys.join('\n');
  return useCallback(() => {
    drafts.clear(joined.split('\n'));
  }, [drafts, joined]);
}
