import { createStore, type StoreApi } from 'zustand/vanilla';
import type { MessageId } from '@/core/domain';

/** How many removed ids are remembered, oldest forgotten first. */
export const REMOVALS_CAP = 1_000;

export interface RemovalsState {
  /**
   * Ids of messages removed (deleted or expired) from storage, whether or not any window held
   * them. The messages store only notes a removal for a chat with a loaded window (so that a chat
   * nobody has open never updates it); a reader of messages that are not in memory, such as the
   * all-chats search, learns of those here.
   */
  ids: Record<MessageId, true>;
  note(ids: readonly MessageId[]): void;
}

export type RemovalsStore = StoreApi<RemovalsState>;

export function createRemovalsStore(): RemovalsStore {
  return createStore<RemovalsState>()((set, get) => ({
    ids: {},
    note: (ids) => {
      if (ids.length === 0) return;
      const fresh = ids.filter((id) => !get().ids[id]);
      if (fresh.length === 0) return;
      set((s) => {
        const next: Record<MessageId, true> = {};
        for (const id of [...Object.keys(s.ids), ...fresh].slice(-REMOVALS_CAP))
          next[id as MessageId] = true;
        return { ids: next };
      });
    },
  }));
}
