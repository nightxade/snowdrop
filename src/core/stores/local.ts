/**
 * Device-local state that Signal doesn't carry: pinned / muted / archived
 * conversations, composer drafts and private notes on contacts. Persisted,
 * and deliberately separate from protocol state so a backend update can
 * never clobber it.
 */
import { parseCustomEmoji, parseCustomEmojiLibrary, type CustomEmoji } from './customEmoji';
import { createStore, type StoreApi } from 'zustand/vanilla';
import {
  asConversationId,
  type ConversationId,
  type LocalConversationState,
  type MuteState,
} from '@/core/domain';
import { emptyRecord, isRecord, type VersionedSchema } from '@/core/persistence';

export const DEFAULT_LOCAL_CONVERSATION: LocalConversationState = Object.freeze({
  pinned: false,
  muted: false,
  archived: false,
});

/**
 * A sticker the user sent recently, for the picker's Recent tab. Identifiers
 * only — never a pack key or image; the image is fetched like any other.
 */
export interface RecentSticker {
  /** Pack id, hex. */
  packId: string;
  stickerId: number;
  emoji?: string;
}

export const MAX_RECENT_STICKERS = 24;

export interface LocalData {
  /** Stickers sent recently, newest first (the picker's Recent tab). */
  recentStickers: RecentSticker[];
  /** Personal custom emoji (images or text emoticons), scoped to this backend/account with the rest of local data. */
  customEmoji: CustomEmoji[];
  conversations: Record<ConversationId, LocalConversationState>;
  /** contactId → private note (profile popout). */
  contactNotes: Record<string, string>;
  /** emoji → times used for a reaction; the hover bar offers the most used. */
  reactionUsage: Record<string, number>;
  /**
   * `${authorId}\u0000${sentAt}` → when we last asked our primary to
   * backfill that message's attachments (patches/signal-cli, "0014:
   * attachment backfill"), so a restart doesn't re-ask for something
   * already pending or already answered. Only gates the *automatic*
   * request on first failure; a user-clicked "Try again" always re-asks
   * (see `useAttachmentUrl`).
   */
  backfillRequested: Record<string, number>;
  /**
   * Conversations accepted on this device, with when: the user pressed
   * Accept, sent a message in them, or they were already there when message
   * requests arrived (`grandfather`). Part of "is this a message request?",
   * see core/domain/messageRequests.
   */
  acceptedChats: Record<ConversationId, number>;
  /**
   * Message requests the user deleted, with when: kept out of the list (the
   * phone's history archive and a backend's peer list can still name them)
   * until the other side writes again.
   */
  deletedChats: Record<ConversationId, number>;
  /**
   * `${authorId}\u0000${sentAt}` → when a voice note from someone else was first played here:
   * the unplayed dot goes away. Signal Desktop keeps this as the message's "viewed" state; here it
   * stays on this device (nothing is sent to the sender).
   */
  playedVoiceNotes: Record<string, number>;
  /**
   * Conversation → send times of the user's own messages that someone else has reacted to or voted
   * on since the chat was last read. Signal Desktop keeps this per reaction and poll vote; the
   * messages are always the user's own, so a send time identifies one. Reading the chat clears it
   * and tells the user's other devices (so the phone drops its notification); it never counts
   * toward the unread badge.
   */
  unreadActivity: Record<ConversationId, number[]>;
  /** `grandfather` has run: existing chats were accepted once, never again. */
  requestsSeeded: boolean;
  /** Demo defaults are applied once per install. */
  seeded: boolean;
}

export interface LocalSeed {
  pinned?: readonly ConversationId[];
  muted?: readonly ConversationId[];
}

export interface LocalState extends LocalData {
  saveCustomEmoji(emoji: CustomEmoji): void;
  removeCustomEmoji(name: string): void;
  patchConversation(id: ConversationId, patch: Partial<LocalConversationState>): void;
  setPinned(id: ConversationId, pinned: boolean): void;
  setMuted(id: ConversationId, muted: MuteState): void;
  /** Archiving unpins and pinning unarchives, as in Signal Desktop. */
  setArchived(id: ConversationId, archived: boolean): void;
  /** New activity (a message arrived or was sent) brings an archived chat back; no-op for any other. */
  unarchive(id: ConversationId): void;
  /** Local only. Clearing a conversation that isn't marked changes nothing. */
  setMarkedUnread(id: ConversationId, markedUnread: boolean): void;
  /** Empty/whitespace-only drafts are removed (with their mentions). */
  setDraft(id: ConversationId, draft: string): void;
  /** The mentions picked for the draft; no-op without a draft. */
  setDraftMentions(id: ConversationId, mentions: readonly { id: string; label: string }[]): void;
  /** Empty notes are removed. */
  setNote(contactId: string, note: string): void;
  /** For an emoji nobody had put on the message yet: joining others says little about taste. */
  noteReactionUsed(emoji: string): void;
  /** Moves (or adds) a sticker to the front of the recents, capped. */
  noteStickerSent(sticker: RecentSticker): void;
  markBackfillRequested(key: string): void;
  /** Local only; a note already marked keeps its first time. */
  markVoiceNotePlayed(key: string): void;
  /** Records that the user's message sent at `sentAt` got a reaction or vote from someone else. */
  noteUnreadActivity(id: ConversationId, sentAt: number): void;
  /** Forgets one message's unread reactions and votes, wherever it is (read on another device, deleted). */
  dropUnreadActivity(sentAt: number): void;
  /** Accepts a conversation on this device (idempotent; also lifts a delete). */
  markAccepted(id: ConversationId, at: number): void;
  /** Hides a deleted message request until `clearDeleted`. */
  markDeleted(id: ConversationId, at: number): void;
  clearDeleted(id: ConversationId): void;
  /** Accepts `ids` that aren't yet and records that this ran, once. */
  grandfather(ids: readonly ConversationId[], at: number): void;
  seedDefaults(seed: LocalSeed): void;
}

export type LocalStore = StoreApi<LocalState>;

export function defaultLocalData(): LocalData {
  return {
    recentStickers: [],
    customEmoji: [],
    conversations: {},
    contactNotes: {},
    reactionUsage: {},
    backfillRequested: {},
    playedVoiceNotes: {},
    acceptedChats: {},
    deletedChats: {},
    unreadActivity: {},
    requestsSeeded: false,
    seeded: false,
  };
}

export function createLocalStore(initial: LocalData = defaultLocalData()): LocalStore {
  return createStore<LocalState>()((set, get) => ({
    ...initial,
    saveCustomEmoji: (value) => {
      const emoji = parseCustomEmoji(value);
      if (!emoji)
        throw new Error('Use a valid emoji and a name with 1–32 letters, numbers, +, - or _.');
      const current = get().customEmoji;
      const index = current.findIndex((item) => item.name === emoji.name);
      const next = [...current];
      if (index < 0) next.push(emoji);
      else next[index] = emoji;
      if (parseCustomEmojiLibrary(next).length !== next.length) {
        throw new Error('Your emoji collection is full. Remove an emoji before adding another.');
      }
      set({ customEmoji: next });
    },
    removeCustomEmoji: (name) => {
      set((s) => ({ customEmoji: s.customEmoji.filter((emoji) => emoji.name !== name) }));
    },

    patchConversation: (id, patch) => {
      set((s) => {
        const current = s.conversations[id] ?? DEFAULT_LOCAL_CONVERSATION;
        const next: LocalConversationState = { ...current, ...patch };
        if (patch.draft !== undefined && patch.draft.trim() === '') {
          delete next.draft;
          delete next.draftMentions;
        }
        if (patch.draftMentions?.length === 0) delete next.draftMentions;
        if (patch.markedUnread === false) delete next.markedUnread;
        return { conversations: { ...s.conversations, [id]: next } };
      });
    },
    setPinned: (id, pinned) => {
      get().patchConversation(id, pinned ? { pinned, archived: false } : { pinned });
    },
    setMuted: (id, muted) => {
      get().patchConversation(id, { muted });
    },
    setArchived: (id, archived) => {
      get().patchConversation(id, archived ? { archived, pinned: false } : { archived });
    },
    unarchive: (id) => {
      if (get().conversations[id]?.archived === true) get().setArchived(id, false);
    },
    setMarkedUnread: (id, markedUnread) => {
      if ((get().conversations[id]?.markedUnread === true) === markedUnread) return;
      get().patchConversation(id, { markedUnread });
    },
    setDraft: (id, draft) => {
      const current = get().conversations[id]?.draft ?? '';
      if (current === draft || (current === '' && draft.trim() === '')) return;
      get().patchConversation(id, { draft });
    },
    setDraftMentions: (id, mentions) => {
      const current = get().conversations[id];
      if (!current?.draft) return;
      const held = current.draftMentions ?? [];
      if (
        held.length === mentions.length &&
        held.every((t, i) => t.id === mentions.at(i)?.id && t.label === mentions.at(i)?.label)
      )
        return;
      get().patchConversation(id, { draftMentions: mentions });
    },
    setNote: (contactId, note) => {
      set((s) => {
        const { [contactId]: _previous, ...rest } = s.contactNotes;
        return { contactNotes: note.trim() === '' ? rest : { ...rest, [contactId]: note } };
      });
    },
    noteReactionUsed: (emoji) => {
      set((s) => {
        const { [emoji]: count = 0, ...others } = s.reactionUsage;
        const mostUsedFirst = (a: [string, number], b: [string, number]) => b[1] - a[1];
        // Keep the map small: only the most used survive, and this one, or a new one never could.
        const kept = Object.entries(others)
          .sort(mostUsedFirst)
          .slice(0, MAX_TRACKED_REACTIONS - 1);
        const usage = [...kept, [emoji, count + 1] as [string, number]].sort(mostUsedFirst);
        return { reactionUsage: Object.fromEntries(usage) };
      });
    },
    noteStickerSent: (sticker) => {
      const entry = parseRecentSticker(sticker);
      if (!entry) return;
      set((s) => ({
        recentStickers: [
          entry,
          ...s.recentStickers.filter(
            (r) => r.packId !== entry.packId || r.stickerId !== entry.stickerId,
          ),
        ].slice(0, MAX_RECENT_STICKERS),
      }));
    },
    markBackfillRequested: (key) => {
      set((s) => {
        const next = { ...s.backfillRequested, [key]: Date.now() };
        // Keep the map small: only the most recently requested survive.
        const kept = Object.entries(next)
          .sort((a, b) => b[1] - a[1])
          .slice(0, MAX_TRACKED_BACKFILL_REQUESTS);
        return { backfillRequested: Object.fromEntries(kept) };
      });
    },
    markVoiceNotePlayed: (key) => {
      if (get().playedVoiceNotes[key] !== undefined) return;
      set((s) => {
        const next = { ...s.playedVoiceNotes, [key]: Date.now() };
        // Keep the map small: past the cap, the earliest played goes (the
        // first inserted among equal times, so a new entry is never the one dropped).
        const entries = Object.entries(next);
        if (entries.length <= MAX_TRACKED_PLAYED_VOICE_NOTES) return { playedVoiceNotes: next };
        let oldest = 0;
        entries.forEach(([, at], i) => {
          if (at < (entries[oldest] as [string, number])[1]) oldest = i;
        });
        entries.splice(oldest, 1);
        return { playedVoiceNotes: Object.fromEntries(entries) };
      });
    },
    noteUnreadActivity: (id, sentAt) => {
      const current = get().unreadActivity[id] ?? [];
      if (current.includes(sentAt)) return;
      // Bounded: past the cap the oldest go (they are long since read on the phone).
      const next = [...current, sentAt].slice(-MAX_UNREAD_ACTIVITY);
      set((s) => ({ unreadActivity: { ...s.unreadActivity, [id]: next } }));
    },
    dropUnreadActivity: (sentAt) => {
      const { unreadActivity } = get();
      if (!Object.values(unreadActivity).some((list) => list.includes(sentAt))) return;
      const next: Record<ConversationId, number[]> = {};
      for (const [key, list] of Object.entries(unreadActivity)) {
        const kept = list.filter((at) => at !== sentAt);
        if (kept.length > 0) next[key as ConversationId] = kept;
      }
      set({ unreadActivity: next });
    },
    markAccepted: (id, at) => {
      const { acceptedChats, deletedChats } = get();
      if (acceptedChats[id] !== undefined && deletedChats[id] === undefined) return;
      const { [id]: _lifted, ...stillDeleted } = deletedChats;
      set({
        acceptedChats: { ...acceptedChats, [id]: acceptedChats[id] ?? at },
        deletedChats: stillDeleted,
      });
    },
    markDeleted: (id, at) => {
      set((s) => {
        const { [id]: _forgotten, ...acceptedChats } = s.acceptedChats;
        // A chat that is gone from here keeps nothing: not its draft, mute, archive, pin or unread reactions.
        const { [id]: _organisation, ...conversations } = s.conversations;
        const { [id]: _activity, ...unreadActivity } = s.unreadActivity;
        return {
          acceptedChats,
          conversations,
          unreadActivity,
          deletedChats: { ...s.deletedChats, [id]: at },
        };
      });
    },
    clearDeleted: (id) => {
      if (get().deletedChats[id] === undefined) return;
      set((s) => {
        const { [id]: _lifted, ...deletedChats } = s.deletedChats;
        return { deletedChats };
      });
    },
    grandfather: (ids, at) => {
      if (get().requestsSeeded) return;
      const acceptedChats = { ...get().acceptedChats };
      for (const id of ids) acceptedChats[id] ??= at;
      set({ acceptedChats, requestsSeeded: true });
    },
    seedDefaults: (seed) => {
      if (get().seeded) return;
      for (const id of seed.pinned ?? []) get().setPinned(id, true);
      for (const id of seed.muted ?? []) get().setMuted(id, true);
      set({ seeded: true });
    },
  }));
}

/**
 * One chat's entry from both sides, field by field. An entry existing means the user set this
 * chat's state here (sync relies on it: a phone's archive flag never overrides it), so `existing`'s
 * `archived` always wins, even when false; a pin or mute it left off is filled from `incoming`.
 */
function mergeConversationEntry(
  existing: LocalConversationState,
  incoming: LocalConversationState,
): LocalConversationState {
  const archived = existing.archived;
  const pinned = existing.pinned || (!existing.archived && incoming.pinned);
  const merged: LocalConversationState = {
    pinned,
    muted: existing.muted !== false ? existing.muted : incoming.muted,
    archived,
  };
  if (existing.markedUnread ?? incoming.markedUnread) merged.markedUnread = true;
  const from = existing.draft !== undefined ? existing : incoming;
  if (from.draft !== undefined) merged.draft = from.draft;
  if (from.draft !== undefined && from.draftMentions) merged.draftMentions = from.draftMentions;
  return merged;
}

const MAX_TRACKED_REACTIONS = 24;
const MAX_TRACKED_BACKFILL_REQUESTS = 200;
const MAX_TRACKED_PLAYED_VOICE_NOTES = 1000;
/** Most unread reaction/vote targets kept per conversation. */
const MAX_UNREAD_ACTIVITY = 100;
/** Offered before the user has reacted enough for a personal top list. */
export const DEFAULT_QUICK_REACTIONS: readonly string[] = ['👍', '❤️', '😂'];

const quickCache = new WeakMap<Record<string, number>, readonly string[]>();

export const localSelectors = {
  conversations: (s: LocalState) => s.conversations,
  conversation: (id: ConversationId) => (s: LocalState) =>
    s.conversations[id] ?? DEFAULT_LOCAL_CONVERSATION,
  draft: (id: ConversationId) => (s: LocalState) => s.conversations[id]?.draft ?? '',
  draftMentions: (id: ConversationId) => (s: LocalState) => s.conversations[id]?.draftMentions,
  voiceNotePlayed: (key: string) => (s: LocalState) => s.playedVoiceNotes[key] !== undefined,
  hasUnreadActivity: (id: ConversationId) => (s: LocalState) => s.unreadActivity[id] !== undefined,
  acceptedHere: (id: ConversationId) => (s: LocalState) => s.acceptedChats[id] !== undefined,
  note: (contactId: string) => (s: LocalState) => s.contactNotes[contactId] ?? '',
  /** The three most used reactions, topped up with defaults. Stable per usage map. */
  quickReactions: (s: LocalState): readonly string[] => {
    let list = quickCache.get(s.reactionUsage);
    if (!list) {
      const used = Object.entries(s.reactionUsage)
        .sort((a, b) => b[1] - a[1])
        .map(([emoji]) => emoji);
      list = [...new Set([...used, ...DEFAULT_QUICK_REACTIONS])].slice(0, 3);
      quickCache.set(s.reactionUsage, list);
    }
    return list;
  },
};

export function selectLocalData(s: LocalState): LocalData {
  return {
    recentStickers: s.recentStickers,
    customEmoji: s.customEmoji,
    conversations: s.conversations,
    contactNotes: s.contactNotes,
    reactionUsage: s.reactionUsage,
    backfillRequested: s.backfillRequested,
    playedVoiceNotes: s.playedVoiceNotes,
    acceptedChats: s.acceptedChats,
    deletedChats: s.deletedChats,
    unreadActivity: s.unreadActivity,
    requestsSeeded: s.requestsSeeded,
    seeded: s.seeded,
  };
}

/**
 * Folds `incoming` into `existing` the same way `mergeSpacesData` does (see
 * there): `existing` wins on a key conflict, anything only `incoming` has
 * is added. Reaction counts are summed rather than overwritten, then
 * re-trimmed to the same cap `noteReactionUsed` keeps.
 */
export function mergeLocalData(existing: LocalData, incoming: LocalData): LocalData {
  const reactionUsage: Record<string, number> = { ...incoming.reactionUsage };
  for (const [emoji, count] of Object.entries(existing.reactionUsage)) {
    reactionUsage[emoji] = (reactionUsage[emoji] ?? 0) + count;
  }
  const trimmed = Object.fromEntries(
    Object.entries(reactionUsage)
      .sort((a, b) => b[1] - a[1])
      .slice(0, MAX_TRACKED_REACTIONS),
  );
  // The later request survives a conflict; this is a dedup cache, not data worth reconciling closely.
  const backfillRequested: Record<string, number> = { ...existing.backfillRequested };
  for (const [key, requestedAt] of Object.entries(incoming.backfillRequested)) {
    backfillRequested[key] = Math.max(backfillRequested[key] ?? 0, requestedAt);
  }
  const trimmedBackfillRequested = Object.fromEntries(
    Object.entries(backfillRequested)
      .sort((a, b) => b[1] - a[1])
      .slice(0, MAX_TRACKED_BACKFILL_REQUESTS),
  );
  const playedVoiceNotes: Record<string, number> = { ...incoming.playedVoiceNotes };
  for (const [key, at] of Object.entries(existing.playedVoiceNotes)) {
    playedVoiceNotes[key] = Math.min(playedVoiceNotes[key] ?? at, at);
  }
  const trimmedPlayed = Object.fromEntries(
    Object.entries(playedVoiceNotes)
      .sort((a, b) => b[1] - a[1])
      .slice(0, MAX_TRACKED_PLAYED_VOICE_NOTES),
  );
  const seen = new Set<string>();
  const recentStickers = [...existing.recentStickers, ...incoming.recentStickers]
    .filter((r) => {
      const key = `${r.packId}:${r.stickerId}`;
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    })
    .slice(0, MAX_RECENT_STICKERS);
  return {
    recentStickers,
    customEmoji: parseCustomEmojiLibrary([...existing.customEmoji, ...incoming.customEmoji]),
    conversations: mergeConversations(existing.conversations, incoming.conversations),
    contactNotes: { ...incoming.contactNotes, ...existing.contactNotes },
    reactionUsage: trimmed,
    backfillRequested: trimmedBackfillRequested,
    playedVoiceNotes: trimmedPlayed,
    // A chat deleted on one side and accepted on the other keeps the
    // existing (current) side's verdict, like every other conflict here.
    acceptedChats: mergeVerdicts(existing, incoming, 'acceptedChats', 'deletedChats'),
    deletedChats: mergeVerdicts(existing, incoming, 'deletedChats', 'acceptedChats'),
    unreadActivity: mergeUnreadActivity(existing.unreadActivity, incoming.unreadActivity),
    requestsSeeded: existing.requestsSeeded || incoming.requestsSeeded,
    seeded: existing.seeded || incoming.seeded,
  };
}

function mergeConversations(
  existing: LocalData['conversations'],
  incoming: LocalData['conversations'],
): LocalData['conversations'] {
  const merged: LocalData['conversations'] = { ...incoming };
  for (const [id, entry] of Object.entries(existing)) {
    const key = id as ConversationId;
    const other = incoming[key];
    merged[key] = other ? mergeConversationEntry(entry, other) : entry;
  }
  return merged;
}

/** Unread is unread on either side: the union per conversation, oldest first, capped. */
function mergeUnreadActivity(
  existing: LocalData['unreadActivity'],
  incoming: LocalData['unreadActivity'],
): LocalData['unreadActivity'] {
  const merged: LocalData['unreadActivity'] = {};
  for (const id of new Set([...Object.keys(existing), ...Object.keys(incoming)])) {
    const key = id as ConversationId;
    const union = [...new Set([...(incoming[key] ?? []), ...(existing[key] ?? [])])]
      .sort((a, b) => a - b)
      .slice(-MAX_UNREAD_ACTIVITY);
    if (union.length > 0) merged[key] = union;
  }
  return merged;
}

/** `existing` wins a conflict between the two maps; anything only `incoming` knows is added. */
function mergeVerdicts(
  existing: LocalData,
  incoming: LocalData,
  own: 'acceptedChats' | 'deletedChats',
  other: 'acceptedChats' | 'deletedChats',
): Record<ConversationId, number> {
  const merged: Record<ConversationId, number> = { ...existing[own] };
  for (const [key, at] of Object.entries(incoming[own])) {
    const id = key as ConversationId;
    if (existing[other][id] === undefined) merged[id] ??= at;
  }
  return merged;
}

/** A valid recent sticker or null; extra fields are dropped. */
export function parseRecentSticker(value: unknown): RecentSticker | null {
  if (!isRecord(value)) return null;
  const { packId, stickerId, emoji } = value;
  if (typeof packId !== 'string' || !/^[\da-f]{1,128}$/u.test(packId)) return null;
  if (typeof stickerId !== 'number' || !Number.isSafeInteger(stickerId) || stickerId < 0)
    return null;
  return {
    packId,
    stickerId,
    ...(typeof emoji === 'string' && emoji !== '' && emoji.length <= 32 ? { emoji } : {}),
  };
}

function parseMute(value: unknown): MuteState {
  if (typeof value === 'boolean') return value;
  if (isRecord(value) && typeof value.until === 'number') return { until: value.until };
  return false;
}

function parseChatTimes(value: unknown): Record<ConversationId, number> {
  const out: Record<ConversationId, number> = {};
  if (!isRecord(value)) return out;
  for (const [key, at] of Object.entries(value)) {
    const id = asConversationId(key);
    if (id && typeof at === 'number' && Number.isFinite(at)) out[id] = at;
  }
  return out;
}

function parseDraftMentions(value: unknown): { id: string; label: string }[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((t: unknown) =>
    isRecord(t) && typeof t.id === 'string' && typeof t.label === 'string'
      ? [{ id: t.id, label: t.label }]
      : [],
  );
}

function parseUnreadActivity(value: unknown): Record<ConversationId, number[]> {
  const out: Record<ConversationId, number[]> = {};
  if (!isRecord(value)) return out;
  for (const [key, raw] of Object.entries(value)) {
    const id = asConversationId(key);
    if (!id || !Array.isArray(raw)) continue;
    const times = [
      ...new Set(
        raw.filter(
          (at): at is number => typeof at === 'number' && Number.isSafeInteger(at) && at > 0,
        ),
      ),
    ].slice(-MAX_UNREAD_ACTIVITY);
    if (times.length > 0) out[id] = times;
  }
  return out;
}

export const localSchema: VersionedSchema<LocalData> = {
  key: 'snowdrop.local',
  // `markedUnread`, `playedVoiceNotes` and `unreadActivity` are optional and
  // simply absent in older data, so they need no migration; a build without
  // them ignores the fields on load.
  version: 1,
  defaults: defaultLocalData,
  parse: (data) => {
    if (!isRecord(data)) return null;
    const conversations: Record<ConversationId, LocalConversationState> = {};
    if (isRecord(data.conversations)) {
      for (const [key, raw] of Object.entries(data.conversations)) {
        const id = asConversationId(key);
        if (!id || !isRecord(raw)) continue;
        const entry: LocalConversationState = {
          pinned: raw.pinned === true,
          muted: parseMute(raw.muted),
          archived: raw.archived === true,
        };
        if (raw.markedUnread === true) entry.markedUnread = true;
        if (typeof raw.draft === 'string' && raw.draft.trim() !== '') {
          entry.draft = raw.draft;
          const mentions = parseDraftMentions(raw.draftMentions);
          if (mentions.length > 0) entry.draftMentions = mentions;
        }
        conversations[id] = entry;
      }
    }
    const contactNotes = emptyRecord<string>();
    if (isRecord(data.contactNotes)) {
      for (const [id, note] of Object.entries(data.contactNotes)) {
        if (typeof note === 'string' && note.trim() !== '') contactNotes[id] = note;
      }
    }
    const reactionUsage = emptyRecord<number>();
    if (isRecord(data.reactionUsage)) {
      for (const [emoji, count] of Object.entries(data.reactionUsage)) {
        if (typeof count === 'number' && Number.isFinite(count) && count > 0 && emoji.length <= 32)
          reactionUsage[emoji] = count;
      }
    }
    const backfillRequested = emptyRecord<number>();
    if (isRecord(data.backfillRequested)) {
      for (const [key, requestedAt] of Object.entries(data.backfillRequested)) {
        if (typeof requestedAt === 'number' && Number.isFinite(requestedAt) && requestedAt > 0)
          backfillRequested[key] = requestedAt;
      }
    }
    const playedVoiceNotes = emptyRecord<number>();
    if (isRecord(data.playedVoiceNotes)) {
      for (const [key, at] of Object.entries(data.playedVoiceNotes)) {
        if (typeof at === 'number' && Number.isFinite(at) && at > 0) playedVoiceNotes[key] = at;
      }
    }
    const recentStickers: RecentSticker[] = [];
    if (Array.isArray(data.recentStickers)) {
      for (const raw of data.recentStickers) {
        const entry = parseRecentSticker(raw);
        if (entry && recentStickers.length < MAX_RECENT_STICKERS) recentStickers.push(entry);
      }
    }
    return {
      recentStickers,
      customEmoji: parseCustomEmojiLibrary(data.customEmoji),
      conversations,
      contactNotes: { ...contactNotes },
      reactionUsage: { ...reactionUsage },
      backfillRequested: { ...backfillRequested },
      playedVoiceNotes: { ...playedVoiceNotes },
      acceptedChats: parseChatTimes(data.acceptedChats),
      deletedChats: parseChatTimes(data.deletedChats),
      unreadActivity: parseUnreadActivity(data.unreadActivity),
      requestsSeeded: data.requestsSeeded === true,
      seeded: data.seeded === true,
    };
  },
};
