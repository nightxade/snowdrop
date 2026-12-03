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
 * takes about 73 characters, so this bound and `MAX_EXPIRED_MESSAGES` keep the
 * record near 730 KB at its fullest and leave the quota to every other key.
 */
export const MAX_DELETED_MESSAGES = 7_500;

/**
 * How many ids of messages that expired (disappearing messages) are kept, in a
 * list of their own so a busy timed chat can never push the user's own deletes
 * out of theirs. Oldest first out, like the other list.
 */
export const MAX_EXPIRED_MESSAGES = 2_500;

interface DeletedData {
  /** Message ids the user deleted (here or on another device), oldest first. */
  ids: string[];
  /** Ids of messages that expired, oldest first. */
  expired: string[];
  /** Conversation → every archived message sent at or before this time is gone. */
  cleared: Record<string, number>;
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
  return {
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
export class DeletedMessages {
  private cache: {
    key: string;
    raw: string | null;
    data: DeletedData;
    ids: Set<string>;
    expired: Set<string>;
  } | null = null;

  constructor(
    private readonly storage: KeyValueStorage,
    private readonly scope: () => string,
  ) {}

  private schema(): VersionedSchema<DeletedData> {
    return {
      key: `${DELETED_MESSAGES_KEY_PREFIX}:${this.scope()}`,
      version: 2,
      defaults: () => ({ ids: [], expired: [], cleared: {} }),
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
    };
    return this.cache;
  }

  private save(entry: NonNullable<DeletedMessages['cache']>): void {
    const schema = this.schema();
    if (
      entry.data.ids.length === 0 &&
      entry.data.expired.length === 0 &&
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
    return entry.ids.has(id) || entry.expired.has(id);
  }

  /** Whether an archived message was deleted (by id, or at or below its chat's cleared mark). */
  isDeleted(message: Pick<Message, 'id' | 'conversationId' | 'sentAt'>): boolean {
    const entry = this.load();
    if (entry.ids.has(message.id) || entry.expired.has(message.id)) return true;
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
      if (entry.ids.has(id) || entry.expired.has(id)) continue;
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

  /** Records a chat delete: everything in the conversation sent at or before `sentAt` is gone. */
  clearUpTo(conversationId: ConversationId, sentAt: number): void {
    if (!Number.isFinite(sentAt) || sentAt <= 0) return;
    const entry = this.load();
    const current = this.clearedUpTo(conversationId);
    if (current !== undefined && current >= sentAt) return;
    entry.data.cleared = { ...entry.data.cleared, [conversationId]: sentAt };
    this.save(entry);
  }
}
