/**
 * Journey build only (`?journeyConfig=<name>`, `vite build --mode journey`): a config tier backed by
 * the directory devserver/journeyConfig.ts serves, standing in for the desktop's config folder in
 * the browser build. Reads and writes go through the memory tier (same guard and bad-file rules as
 * the Rust service); the directory is polled, and what changed outside is reported like the
 * watcher's events.
 */
import { ignored } from '@/core/lib';
import { createMemoryConfigTier } from './configTier/memoryPort';
import type { ConfigTierPort } from './configTier/types';

const POLL_MS = 100;

export function createJourneyConfigTier(name: string): ConfigTierPort {
  const url = (query = '') => `/__journey-config/${encodeURIComponent(name)}/${query}`;
  const memory = createMemoryConfigTier();
  // What the directory held when last looked at, to tell the window's own writes from outside ones.
  let seen: Record<string, string> = {};

  const fetchFiles = async (): Promise<Record<string, string>> =>
    (await (await fetch(url())).json()) as Record<string, string>;

  const sync = async (): Promise<void> => {
    const now = await fetchFiles();
    const changes: [string, string | null][] = [];
    for (const [rel, text] of Object.entries(now)) {
      if (memory.files.get(rel) !== text) changes.push([rel, text]);
    }
    for (const rel of memory.files.keys()) {
      if (!(rel in now) && rel in seen) changes.push([rel, null]);
    }
    // All at once: a snapshot with config.json but not yet the theme file it names would be a
    // state the real watcher never reports.
    if (changes.length > 0) memory.outsideMany(changes);
    seen = now;
  };

  return {
    read: async () => {
      await sync();
      return memory.read();
    },
    write: async (rel, text, base) => {
      await sync();
      const outcome = await memory.write(rel, text, base);
      if (outcome.status === 'written') {
        await fetch(url(`?rel=${encodeURIComponent(rel)}`), { method: 'PUT', body: text });
        seen = { ...seen, [rel]: text };
      }
      return outcome;
    },
    remove: async (rel, base) => {
      await sync();
      const outcome = await memory.remove(rel, base);
      if (outcome.status === 'written') {
        await fetch(url(`?rel=${encodeURIComponent(rel)}`), { method: 'DELETE' });
        const { [rel]: _gone, ...rest } = seen;
        seen = rest;
      }
      return outcome;
    },
    onChange: async (handler) => {
      const stop = await memory.onChange(handler);
      const timer = window.setInterval(() => {
        void sync().catch(ignored('the next poll tries again'));
      }, POLL_MS);
      return () => {
        window.clearInterval(timer);
        stop();
      };
    },
  };
}
