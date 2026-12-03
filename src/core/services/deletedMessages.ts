import type { ConversationId, Message, MessageId } from '@/core/domain';
import {
  emptyRecord,
  isRecord,
  loadVersioned,
  saveVersioned,
  type KeyValueStorage,
  type VersionedSchema,
} from '@/core/persistence';

/** The record is `${DELETED_MESSAGES_KEY_PREFIX}:${scope}` (scoped per account in `app/dataScope.ts`). */
export const DELETED_MESSAGES_KEY_PREFIX = 'snowdrop.deleted';

/**
 * How many single-message tombstones are kept per account. Past it the oldest
 * go (a deleted message that old comes back only if the archive still holds it
 * and something pages that far). Chat deletes are one mark per conversation
 * and never count against this.
 *
 * The record is one localStorage value, rewritten whole on every change, and
 * localStorage has a quota of about 5 MB for the whole origin. Sealed, an id
 * takes about 73 characters, so this bound, `MAX_EXPIRED_MESSAGES` and
 * `MAX_CHAT_TOMBSTONES` (12,500 ids in all) keep the record near 920 KB at its
 * fullest and leave the quota to every other key.
 */
export const MAX_DELETED_MESSAGES = 7_500;

/**
 * How many ids of messages that expired (disappearing messages) are kept, in a
 * list of their own so a busy timed chat can never push the user's own deletes
 * out of theirs. Oldest first out, like the other list.
 */
export const MAX_EXPIRED_MESSAGES = 2_500;

/**
 * How many ids of messages removed by a chat delete are kept, in a list of their own so a few big
 * chat deletes can never push the user's single-message deletes out. Oldest first out.
 */
export const MAX_CHAT_TOMBSTONES = 2_500;

interface DeletedData {
  /** Message ids the user deleted (here or on another device), oldest first. */
  ids: string[];
  /** Ids of messages that expired, oldest first. */
  expired: string[];
  /** Conversation → every archived message sent at or before this time is gone. */
  cleared: Record<string, number>;
  /** Conversation → when the mark was written (local time); a mark is never later than this. */
  clearedAt: Record<string, number>;
  /** Ids of messages a chat delete removed, oldest first. */
  chats: string[];
}

function idList(value: unknown): string[] {
  const ids: string[] = [];
  if (Array.isArray(value)) {
    for (const id of value) if (typeof id === 'string' && id !== '') ids.push(id);
  }
  return ids;
}

function parse(data: unknown): DeletedData | null {
  if (!isRecord(data)) return null;
  const cleared = emptyRecord<number>();
  if (isRecord(data.cleared)) {
    for (const [key, at] of Object.entries(data.cleared)) {
      if (typeof at === 'number' && Number.isFinite(at) && at > 0) cleared[key] = at;
    }
  }
  const clearedAt = emptyRecord<number>();
  if (isRecord(data.clearedAt)) {
    for (const [key, at] of Object.entries(data.clearedAt)) {
      if (typeof at === 'number' && Number.isFinite(at) && at > 0) clearedAt[key] = at;
    }
  }
  return {
    chats: idList(data.chats).slice(-MAX_CHAT_TOMBSTONES),
    clearedAt: { ...clearedAt },
    ids: idList(data.ids).slice(-MAX_DELETED_MESSAGES),
    expired: idList(data.expired).slice(-MAX_EXPIRED_MESSAGES),
    cleared: { ...cleared },
  };
}

/**
 * What the user deleted for themselves (here, or on another of their devices)
 * that the phone's history archive still holds: the archive is a snapshot with
 * no deletion marker, so without this record a deleted message comes back the
 * next time something pages or imports the archive.
 *
 * Entries, per account and kept in the local key-value storage (so encrypted
 * with everything else on the desktop; nothing new in plaintext): single
 * messages the user deleted by their id (author and sent time, the key the
 * archive and the sync use), the ids of messages that expired (a separate,
 * smaller list, so neither can evict the other), and a per-conversation "cleared up to sent time T" mark for a
 * chat delete. Archive writes consult all of it (`keep`); live messages only the per-id entries
 * (`isTombstoned`), so a replay after a restart cannot bring a deleted message back, while a live
 * message is never held back by a chat's cleared mark (a sender's clock can sit below it).
 *
 * Removed with the rest of the account's data (`app/dataScope.ts`).
 */
/** How far past this device's clock a stored mark may be before it counts as nonsense (clock skew is not). */
const MARK_FUTURE_SLACK_MS = 24 * 60 * 60 * 1000;

export class DeletedMessages {
  private cache: {
    key: string;
    raw: string | null;
    data: DeletedData;
    ids: Set<string>;
    expired: Set<string>;
    chats: Set<string>;
  } | null = null;

  constructor(
    private readonly storage: KeyValueStorage,
    private readonly scope: () => string,
    private readonly now: () => number = Date.now,
  ) {}

  private schema(): VersionedSchema<DeletedData> {
    return {
      key: `${DELETED_MESSAGES_KEY_PREFIX}:${this.scope()}`,
      version: 2,
      defaults: () => ({ ids: [], expired: [], cleared: {}, clearedAt: {}, chats: [] }),
      // Version 1 had only the user's deletes (`ids`); they stay that, and `expired` starts empty.
      migrations: { 2: (data) => data },
      parse,
    };
  }

  /** The record as stored now; re-read only when the stored text changed (a sign-out, another scope). */
  private load(): NonNullable<DeletedMessages['cache']> {
    const schema = this.schema();
    const raw = this.storage.getItem(schema.key);
    if (this.cache && this.cache.key === schema.key && this.cache.raw === raw) return this.cache;
    const data = loadVersioned(this.storage, schema);
    this.cache = {
      key: schema.key,
      raw,
      data,
      ids: new Set(data.ids),
      expired: new Set(data.expired),
      chats: new Set(data.chats),
    };
    if (this.normaliseMarks(this.cache.data)) this.save(this.cache);
    return this.cache;
  }

  /**
   * A mark is a sent time (a sender's clock), so it is never trusted past when it was written:
   * clamped to its write time. This device's clock never lowers a mark that has one: it may be
   * slow or wrong at this load (a dead clock battery, a resumed VM), and a mark at or below its
   * write time was already checked when it was written. Only a record without a write time falls
   * back to this clock: a mark more than a day past it, which no real delete leaves, is clamped to
   * it, and the record gets a write time so it is never re-clamped. Returns whether anything changed.
   */
  private normaliseMarks(data: DeletedData): boolean {
    const now = this.now();
    let changed = false;
    for (const [key, mark] of Object.entries(data.cleared)) {
      const wrote = Object.hasOwn(data.clearedAt, key) ? data.clearedAt[key] : undefined;
      const limit = wrote ?? (mark > now + MARK_FUTURE_SLACK_MS ? now : mark);
      const kept = Math.min(mark, limit);
      if (wrote === undefined) {
        data.clearedAt = { ...data.clearedAt, [key]: kept };
        changed = true;
      }
      if (mark !== kept) {
        data.cleared = { ...data.cleared, [key]: kept };
        changed = true;
      }
    }
    return changed;
  }

  private save(entry: NonNullable<DeletedMessages['cache']>): void {
    const schema = this.schema();
    if (
      entry.data.ids.length === 0 &&
      entry.data.expired.length === 0 &&
      entry.data.chats.length === 0 &&
      Object.keys(entry.data.cleared).length === 0
    ) {
      this.storage.removeItem(schema.key);
    } else {
      saveVersioned(this.storage, schema, entry.data);
    }
    // Memory stays what was decided even if storage refused the write.
    entry.raw = this.storage.getItem(schema.key);
    this.cache = entry;
  }

  /**
   * Whether this very message was deleted or expired (by id only). What a live message is checked
   * against: the cleared mark is the sent time of a message of the sender the phone named, so
   * another sender's clock can sit below it while the message is new.
   */
  isTombstoned(id: MessageId): boolean {
    const entry = this.load();
    return entry.ids.has(id) || entry.expired.has(id) || entry.chats.has(id);
  }

  /** Whether an archived message was deleted (by id, or at or below its chat's cleared mark). */
  isDeleted(message: Pick<Message, 'id' | 'conversationId' | 'sentAt'>): boolean {
    const entry = this.load();
    if (entry.ids.has(message.id) || entry.expired.has(message.id) || entry.chats.has(message.id))
      return true;
    const at = Object.hasOwn(entry.data.cleared, message.conversationId)
      ? entry.data.cleared[message.conversationId]
      : undefined;
    return at !== undefined && message.sentAt <= at;
  }

  /** A copy of `messages` without the deleted ones. */
  keep<T extends Pick<Message, 'id' | 'conversationId' | 'sentAt'>>(messages: readonly T[]): T[] {
    const kept = messages.filter((m) => !this.isDeleted(m));
    return kept.length === messages.length ? [...messages] : kept;
  }

  /** The conversation's cleared mark: every archived message sent at or before it is gone. */
  clearedUpTo(conversationId: ConversationId): number | undefined {
    const { cleared } = this.load().data;
    return Object.hasOwn(cleared, conversationId) ? cleared[conversationId] : undefined;
  }

  /** Records deleted messages (one write for the batch); the oldest entries go past the bound. */
  addMessages(ids: readonly MessageId[]): void {
    const entry = this.load();
    const fresh: MessageId[] = [];
    for (const id of ids) {
      if (entry.ids.has(id)) continue;
      // A message the user deletes after it expired is theirs now: it moves lists.
      if (entry.expired.delete(id)) entry.data.expired = entry.data.expired.filter((x) => x !== id);
      entry.ids.add(id);
      fresh.push(id);
    }
    if (fresh.length === 0) return;
    entry.data.ids.push(...fresh);
    if (entry.data.ids.length > MAX_DELETED_MESSAGES) {
      for (const dropped of entry.data.ids.splice(0, entry.data.ids.length - MAX_DELETED_MESSAGES))
        entry.ids.delete(dropped);
    }
    this.save(entry);
  }

  /** Records messages that expired (one write for the batch); the oldest go past their own bound. */
  addExpired(ids: readonly MessageId[]): void {
    const entry = this.load();
    const fresh: MessageId[] = [];
    for (const id of ids) {
      if (entry.ids.has(id) || entry.expired.has(id) || entry.chats.has(id)) continue;
      entry.expired.add(id);
      fresh.push(id);
    }
    if (fresh.length === 0) return;
    entry.data.expired.push(...fresh);
    if (entry.data.expired.length > MAX_EXPIRED_MESSAGES) {
      for (const dropped of entry.data.expired.splice(
        0,
        entry.data.expired.length - MAX_EXPIRED_MESSAGES,
      ))
        entry.expired.delete(dropped);
    }
    this.save(entry);
  }

  /**
   * Records the messages a chat delete removed (given newest first), in their own bounded list;
   * the oldest go past the bound, and the single-message deletes never do.
   */
  addChatMessages(ids: readonly MessageId[]): void {
    const entry = this.load();
    const fresh: MessageId[] = [];
    for (const id of ids) {
      if (entry.ids.has(id) || entry.chats.has(id)) continue;
      if (entry.expired.delete(id)) entry.data.expired = entry.data.expired.filter((x) => x !== id);
      entry.chats.add(id);
      fresh.push(id);
    }
    if (fresh.length === 0) return;
    // Stored oldest first: the newest of the batch sit last and are the last to go.
    entry.data.chats.push(...fresh.reverse());
    if (entry.data.chats.length > MAX_CHAT_TOMBSTONES) {
      for (const dropped of entry.data.chats.splice(
        0,
        entry.data.chats.length - MAX_CHAT_TOMBSTONES,
      ))
        entry.chats.delete(dropped);
    }
    this.save(entry);
  }

  /**
   * Records a chat delete: everything in the conversation sent at or before `sentAt` is gone.
   * The mark is a sender's clock, so it is clamped to `at`, when the delete happened (the delete
   * sync's server receive time, else this clock's now): never later than that.
   */
  clearUpTo(conversationId: ConversationId, sentAt: number, at?: number): void {
    if (!Number.isFinite(sentAt) || sentAt <= 0) return;
    // The server's time is the true one: this clock, if slow, must not pull the mark below it.
    const wrote = at !== undefined && Number.isFinite(at) && at > 0 ? at : this.now();
    const mark = Math.min(sentAt, wrote);
    const entry = this.load();
    const current = this.clearedUpTo(conversationId);
    if (current !== undefined && current >= mark) return;
    entry.data.cleared = { ...entry.data.cleared, [conversationId]: mark };
    entry.data.clearedAt = { ...entry.data.clearedAt, [conversationId]: wrote };
    this.save(entry);
  }
}
