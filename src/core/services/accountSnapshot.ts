/**
 * The chats and contacts as they were last shown, kept (in the app's encrypted storage) so that a start with
 * a refused account can still show them: the backend can list nothing then, and the message store holds no
 * names. Photo links are left out (they end with the session). Verification marks are never in these
 * records: they are only ever asked of the backend, so nothing here can show somebody as verified.
 */
import type { Contact, Conversation } from '@/core/domain';
import { ignore } from '@/core/lib';
import { isRecord, type KeyValueStorage } from '@/core/persistence';
import type { Stores } from '@/core/stores';

/** The saved record is `${SNAPSHOT_KEY_PREFIX}:${scope}` (see `app/dataScope.ts`). */
export const SNAPSHOT_KEY_PREFIX = 'snowdrop.accountSnapshot';

/** Beyond this nothing is saved: localStorage is one quota (about 5 MB) that settings and drafts share. */
export const MAX_SNAPSHOT_CHARS = 1_000_000;

export class AccountSnapshot {
  constructor(
    private readonly stores: Stores,
    private readonly storage: KeyValueStorage,
    private readonly scope: () => string,
  ) {}

  private key(): string {
    return `${SNAPSHOT_KEY_PREFIX}:${this.scope()}`;
  }

  /** Saves what is shown now; only what a completed sync has filled. */
  save(): void {
    const { session, contacts, conversations } = this.stores;
    const { phase, self } = session.getState();
    if ((phase !== 'ready' && phase !== 'degraded') || !self) return;
    const strip = <T extends { avatarUrl?: string }>({ avatarUrl: _url, ...entry }: T) => entry;
    const record = JSON.stringify({
      self: strip(self),
      contacts: Object.values(contacts.getState().byId).map(strip),
      conversations: Object.values(conversations.getState().byId).map(strip),
    });
    if (record.length > MAX_SNAPSHOT_CHARS) return;
    try {
      this.storage.setItem(this.key(), record);
    } catch (error) {
      ignore(error, 'storage full or blocked: the last saved chats stay');
    }
  }

  /** Fills the stores from what was saved; false if there is nothing usable. */
  restore(): boolean {
    let saved: unknown;
    try {
      saved = JSON.parse(this.storage.getItem(this.key()) ?? 'null');
    } catch (error) {
      ignore(error, 'an unreadable record is as good as none');
      return false;
    }
    if (!isRecord(saved) || !isRecord(saved.self)) return false;
    const { contacts, conversations } = saved;
    if (!Array.isArray(contacts) || !Array.isArray(conversations)) return false;
    this.stores.session.getState().setSelf(saved.self as unknown as Contact);
    this.stores.contacts.getState().upsertMany(contacts as Contact[]);
    this.stores.conversations.getState().upsertMany(conversations as Conversation[]);
    return true;
  }
}
