/**
 * Cached contacts and groups for one account.
 *
 * `listContacts` can be slow — signal-cli refreshes stale profiles from the
 * Signal servers while answering — so it never blocks connecting: it runs in
 * the background with a long timeout, concurrent callers share one request,
 * and a failure leaves the previous (possibly empty) cache in place. Results
 * are reused for a long TTL and refreshed on the events that make them stale
 * (contacts sync, a message from someone unknown, a group we don't know).
 */
import { ignore, ignored } from '@/core/lib';
import {
  groupConversationId,
  type AvatarRef,
  type Contact,
  type Conversation,
  type ConversationId,
} from '@/core/domain';
import type { Cancel, Scheduler } from '@/core/lib';
import type { KeyValueStorage } from '@/core/lib';
import type { SelfIdentity } from './identity';
import { leftGroupsStorageKey } from './storageKeys';
import { toContact, toGroupConversation } from './normalise/directory';
import type { DirectPeers } from './peers';
import type { JsonRpcClient } from './rpc';
import { wireContacts, wireGroups, type WireGroup } from './wire';

/** Cached directory data is reused this long before a call re-lists it. */
export const DIRECTORY_TTL_MS = 10 * 60_000;
/** listContacts may fetch profiles from Signal's servers. */
const CONTACTS_TIMEOUT_MS = 180_000;
/** Coalesces refreshes triggered by bursts of messages from unknown senders. */
const REFRESH_DEBOUNCE_MS = 10_000;
/** How many refresh reasons are remembered (see `scheduleContactsRefresh`). */
const MAX_REFRESH_REASONS = 500;

export interface DirectoryDeps {
  rpc: JsonRpcClient;
  now: () => number;
  scheduler: Scheduler;
  identity: () => SelfIdentity;
  /** Learns number↔ACI peer aliases and resolves a peer to its canonical id. */
  peers: () => DirectPeers | null;
  /** A contact appeared or changed after a (re)load. */
  onContactChanged: (contact: Contact) => void;
  /** A group appeared or changed after a (re)load (not from a group-update envelope). */
  onGroupChanged: (conversation: Conversation) => void;
  /**
   * A person's or group's picture may have changed (the profile was fetched
   * again with a different photo, the group was updated): drop what was
   * cached for it.
   */
  onAvatarChanged?: (ref: AvatarRef) => void;
  /** Where the groups this device left are remembered (see `markLeft`). */
  storage?: KeyValueStorage | undefined;
  debug: (message: string, detail?: unknown) => void;
}

/** The request of one kind in flight, and the single follow-up queued behind it (see `Directory.join`). */
interface LoadSlot {
  running: Promise<void> | null;
  next: Promise<void> | null;
}

/** Key of a DM's local state in `Directory.mutatedAt` (group keys are conversation ids). */
const dmKey = (id: string): string => `dm:${id}`;

export class Directory {
  private readonly contacts = new Map<string, Contact>();
  private readonly dmTimers = new Map<string, number>();
  private readonly groups = new Map<ConversationId, Conversation>();
  /**
   * Photos this session set on a group, as data: URIs. listGroups reports no
   * photo, so until the picture is fetched from signal-cli's own store
   * (`getAvatar`, see avatars.ts) this is what the group shows.
   */
  private readonly groupAvatars = new Map<ConversationId, string>();
  /**
   * Per group, how many times its photo may have changed since this session
   * began (a group update, our own change). Stamped on the conversation as
   * `avatarVersion`, so a shown avatar knows to fetch again.
   */
  private readonly groupAvatarRevisions = new Map<ConversationId, number>();
  /** Raw ids of groups this device left; loaded from storage on first use. */
  private left: Set<string> | null = null;
  private contactsLoadedAt = -Infinity;
  private groupsLoadedAt = -Infinity;
  /**
   * Orders requests against local changes. A listing takes a number when it
   * starts; every change an event (or a single fetch) makes to one
   * conversation takes a later one, in `mutatedAt`. A listing that comes back
   * must not overwrite what changed after it started: its reply may predate it.
   */
  private seq = 0;
  /** When each conversation's timer, group state, or avatar was last set locally, in `seq` terms. */
  private readonly mutatedAt = new Map<string, number>();
  private readonly contactsLoad: LoadSlot = { running: null, next: null };
  private readonly groupsLoad: LoadSlot = { running: null, next: null };
  private refreshTimer: Cancel | null = null;
  /** When a refresh was last asked for each reason (see `scheduleContactsRefresh`). */
  private readonly refreshedFor = new Map<string, number>();
  /** Bumped by reset(): late results from a previous account are discarded. */
  private epoch = 0;

  constructor(private readonly deps: DirectoryDeps) {}

  reset(): void {
    this.epoch++;
    this.contacts.clear();
    this.dmTimers.clear();
    this.groups.clear();
    this.groupAvatars.clear();
    this.groupAvatarRevisions.clear();
    this.left = null;
    this.contactsLoadedAt = -Infinity;
    this.groupsLoadedAt = -Infinity;
    this.mutatedAt.clear();
    this.contactsLoad.running = this.contactsLoad.next = null;
    this.groupsLoad.running = this.groupsLoad.next = null;
    this.refreshTimer?.();
    this.refreshTimer = null;
    this.refreshedFor.clear();
  }

  contact(id: string): Contact | undefined {
    return this.contacts.get(id);
  }

  hasContact(id: string): boolean {
    return this.contacts.has(id);
  }

  allContacts(): Contact[] {
    return [...this.contacts.values()];
  }

  dmTimer(id: string): number {
    return this.dmTimers.get(id) ?? 0;
  }

  setDmTimer(id: string, seconds: number): void {
    this.dmTimers.set(id, seconds);
    this.touch(dmKey(id));
  }

  /** Records a local change to one conversation (see `mutatedAt`). */
  private touch(key: string): void {
    this.mutatedAt.set(key, ++this.seq);
  }

  /** Whether `key` was changed locally after the request numbered `startedAt` began. */
  private changedSince(key: string, startedAt: number): boolean {
    return (this.mutatedAt.get(key) ?? 0) > startedAt;
  }

  group(id: ConversationId): Conversation | undefined {
    return this.groups.get(id);
  }

  allGroups(): Conversation[] {
    return [...this.groups.values()];
  }

  setGroup(conv: Conversation): void {
    this.groups.set(conv.id, conv);
    this.touch(conv.id);
  }

  /** Remembers a photo just set on a group (see `groupAvatars`) and returns the group with it. */
  rememberGroupAvatar(id: ConversationId, dataUri: string): Conversation | undefined {
    this.groupAvatars.set(id, dataUri);
    this.groupAvatarRevisions.set(id, (this.groupAvatarRevisions.get(id) ?? 0) + 1);
    const group = this.groups.get(id);
    if (!group) return undefined;
    const next = this.withAvatar({ ...group });
    this.groups.set(id, next);
    this.touch(id);
    return next;
  }

  /** A group update arrived: its photo may be new. */
  private bumpGroupAvatar(id: ConversationId): void {
    this.groupAvatarRevisions.set(id, (this.groupAvatarRevisions.get(id) ?? 0) + 1);
    this.deps.onAvatarChanged?.({ kind: 'group', id });
  }

  private withAvatar(conv: Conversation): Conversation {
    const avatarUrl = this.groupAvatars.get(conv.id);
    const avatarVersion = this.groupAvatarRevisions.get(conv.id);
    return {
      ...conv,
      ...(avatarUrl ? { avatarUrl } : {}),
      ...(avatarVersion ? { avatarVersion } : {}),
    };
  }

  private leftIds(): Set<string> {
    if (this.left) return this.left;
    const found = new Set<string>();
    const key = leftGroupsStorageKey(this.deps.identity().selfId);
    try {
      const parsed: unknown = JSON.parse(this.deps.storage?.getItem(key) ?? '[]');
      if (Array.isArray(parsed)) for (const id of parsed) if (typeof id === 'string') found.add(id);
    } catch (error) {
      ignore(
        error,
        'a damaged list is the same as none: the group just won’t be kept after a restart',
      );
    }
    this.left = found;
    return found;
  }

  /**
   * Remembers that this device left a group. signal-cli keeps the group but
   * lists it as not joined, and a group we merely aren't in (an invite, a
   * request, one we never opened) must stay out of the list, so only the ones
   * we left are kept, and listed as `left`.
   */
  markLeft(rawGroupId: string): void {
    const ids = this.leftIds();
    ids.add(rawGroupId);
    try {
      this.deps.storage?.setItem(
        leftGroupsStorageKey(this.deps.identity().selfId),
        JSON.stringify([...ids]),
      );
    } catch (error) {
      ignore(error, 'storage full or blocked: the group stays listed for this session');
    }
  }

  /** The group as we now know it after leaving: no longer ours to edit, history kept. */
  leftConversation(conv: Conversation, selfId: string): Conversation {
    const next: Conversation = {
      ...conv,
      memberIds: conv.memberIds.filter((m) => m !== selfId),
      adminIds: conv.adminIds.filter((m) => m !== selfId),
      left: true,
    };
    this.groups.set(next.id, next);
    this.touch(next.id);
    return next;
  }

  /** A listed group as a conversation: joined, or one we left; null for any other. */
  private toConversation(raw: WireGroup, resolve: (id: string) => string): Conversation | null {
    if (!raw.isMember && !this.leftIds().has(raw.id)) return null;
    const conv = this.withAvatar(toGroupConversation(raw, resolve, 0));
    return raw.isMember ? conv : { ...conv, left: true };
  }

  /** Next listGroups call re-lists (e.g. a message arrived for an unknown group). */
  invalidateGroups(): void {
    this.groupsLoadedAt = -Infinity;
  }

  /**
   * Re-lists contacts soon (debounced), e.g. after a message from a stranger.
   * With a `reason` (who was unknown, which sync type was not understood) the
   * same reason asks at most once per `DIRECTORY_TTL_MS`: a listing does not
   * change what it could not tell us, so asking again for it is only load.
   */
  scheduleContactsRefresh(reason?: string): void {
    if (reason !== undefined) {
      const now = this.deps.now();
      const last = this.refreshedFor.get(reason);
      if (last !== undefined && now - last < DIRECTORY_TTL_MS) return;
      if (this.refreshedFor.size >= MAX_REFRESH_REASONS) {
        for (const [key, at] of this.refreshedFor) {
          if (now - at >= DIRECTORY_TTL_MS) this.refreshedFor.delete(key);
        }
        // Still full of recent ones: forget the oldest (insertion order) rather than grow.
        while (this.refreshedFor.size >= MAX_REFRESH_REASONS) {
          const oldest = this.refreshedFor.keys().next();
          if (oldest.done) break;
          this.refreshedFor.delete(oldest.value);
        }
      }
      this.refreshedFor.set(reason, now);
    }
    if (this.refreshTimer) return;
    this.refreshTimer = this.deps.scheduler.setTimeout(() => {
      this.refreshTimer = null;
      void this.loadContacts(true);
    }, REFRESH_DEBOUNCE_MS);
  }

  /**
   * Loads (or reuses) contacts. Never rejects: on failure the cache stays as
   * it was and the next call tries again.
   */
  async loadContacts(force = false): Promise<Contact[]> {
    const fresh = this.deps.now() - this.contactsLoadedAt <= DIRECTORY_TTL_MS;
    if (force || !fresh) await this.join(this.contactsLoad, () => this.fetchContacts(), force);
    return this.allContacts();
  }

  async loadGroups(force = false): Promise<Conversation[]> {
    const fresh = this.deps.now() - this.groupsLoadedAt <= DIRECTORY_TTL_MS;
    if (force || !fresh) await this.join(this.groupsLoad, () => this.fetchGroups(), force);
    return this.allGroups();
  }

  /**
   * Runs `fetch`, or shares the request already in flight. `force` means
   * "ignore the TTL", and callers that force because of an event need data
   * newer than that event, which a request that started before it may not
   * have: so a forced call during a request queues exactly one follow-up,
   * started when the current one ends, that every forced caller then shares.
   * An unforced call just joins whatever is in flight.
   */
  private join(slot: LoadSlot, fetch: () => Promise<void>, force: boolean): Promise<void> {
    const running = slot.running;
    if (!running) return this.begin(slot, fetch);
    if (!force) return running;
    if (!slot.next) {
      const epoch = this.epoch;
      const next: Promise<void> = running
        .catch(ignored('the failure belongs to the call that started it; this one lists afresh'))
        .then(() => {
          // After reset() the slot belongs to another account: nothing to follow up.
          if (epoch !== this.epoch) return undefined;
          if (slot.next === next) slot.next = null;
          return this.begin(slot, fetch);
        });
      slot.next = next;
    }
    return slot.next;
  }

  /** Starts a request. Cleared only by the one that set it (after reset() a late finish must not null a new account's). */
  private begin(slot: LoadSlot, fetch: () => Promise<void>): Promise<void> {
    const own: Promise<void> = fetch().finally(() => {
      if (slot.running === own) slot.running = null;
    });
    slot.running = own;
    return own;
  }

  /**
   * Self-aliases first, then fold a peer to whichever form DirectPeers has
   * history under — the same precedence as the normaliser, so group member
   * and admin ids match message authors and the contacts store.
   */
  private resolveMember(groups: readonly WireGroup[]): (id: string) => string {
    const identity = this.deps.identity();
    const peers = this.deps.peers();
    // Members carry both identifiers: learn the pairs first, since groups can
    // load before the contact listing that would otherwise teach them.
    for (const g of groups) {
      const everyone = [
        ...g.members,
        ...g.admins,
        ...(g.pendingMembers ?? []),
        ...(g.requestingMembers ?? []),
        ...(g.banned ?? []),
      ];
      for (const m of everyone) {
        identity.learnPair(m.uuid ?? undefined, m.number ?? undefined);
        peers?.learnPair(m.uuid ?? undefined, m.number ?? undefined);
      }
    }
    return (id) => {
      const self = identity.resolve(id);
      return self === id ? (peers?.resolve(id) ?? id) : self;
    };
  }

  /**
   * Lists one group now (after a group update). Null when it is not ours to
   * show: a group we never joined (an invite, a request), or a reply that
   * belongs to an earlier connection. A group we were in that now lists us as
   * not a member is marked left (as if we had left it) and returned as such.
   */
  async fetchGroup(groupId: string): Promise<Conversation | null> {
    const epoch = this.epoch;
    const [raw] = await this.deps.rpc.call('listGroups', { groupId: [groupId] }, wireGroups);
    if (epoch !== this.epoch || !raw) return null;
    const id = groupConversationId(raw.id);
    this.bumpGroupAvatar(id);
    const resolve = this.resolveMember([raw]);
    let conv = this.toConversation(raw, resolve);
    if (!conv && this.groups.get(id) && !this.groups.get(id)?.left) {
      this.markLeft(raw.id);
      conv = this.toConversation(raw, resolve);
    }
    if (!conv) return null;
    this.groups.set(conv.id, conv);
    this.touch(conv.id);
    return conv;
  }

  private async fetchContacts(): Promise<void> {
    const epoch = this.epoch;
    const startedAt = ++this.seq;
    const startedClock = this.deps.now();
    let raw;
    try {
      // allRecipients: group members we've never messaged still get names.
      raw = await this.deps.rpc.call('listContacts', { allRecipients: true }, wireContacts, {
        timeoutMs: CONTACTS_TIMEOUT_MS,
      });
    } catch (error) {
      this.deps.debug('listContacts failed; keeping cached contacts', error);
      // Whatever is cached may be what made us ask: the next access asks again.
      if (epoch === this.epoch) this.contactsLoadedAt = -Infinity;
      return;
    }
    if (epoch !== this.epoch) return;
    const identity = this.deps.identity();
    const peers = this.deps.peers();
    const next = new Map<string, Contact>();
    const timers = new Map<string, number>();
    for (const c of raw) {
      identity.learnPair(c.uuid, c.number);
      peers?.learnPair(c.uuid, c.number);
      const contact = toContact(c, identity.selfId);
      if (!contact) continue;
      // Self-aliases first (isSelf), then fold to whichever form DirectPeers
      // already has history under — same precedence as the normaliser.
      const selfResolved = identity.resolve(contact.id);
      const id =
        selfResolved === contact.id ? (peers?.resolve(contact.id) ?? contact.id) : selfResolved;
      next.set(
        id,
        id === contact.id ? contact : { ...contact, id, isSelf: selfResolved !== contact.id },
      );
      if (c.messageExpirationTime > 0) timers.set(id, c.messageExpirationTime);
    }
    // A timer an envelope set after this request began is newer than its reply.
    for (const [id, seconds] of this.dmTimers) {
      if (this.changedSince(dmKey(id), startedAt)) timers.set(id, seconds);
    }
    this.dmTimers.clear();
    for (const [id, seconds] of timers) this.dmTimers.set(id, seconds);
    const before = new Map(this.contacts);
    this.contacts.clear();
    for (const [id, contact] of next) this.contacts.set(id, contact);
    this.contactsLoadedAt = startedClock;
    for (const contact of next.values()) {
      const prev = before.get(contact.id);
      if (!prev || JSON.stringify(prev) !== JSON.stringify(contact)) {
        if (
          prev &&
          (prev.hasAvatar !== contact.hasAvatar || prev.avatarVersion !== contact.avatarVersion)
        ) {
          this.deps.onAvatarChanged?.({ kind: 'contact', id: contact.id });
        }
        this.deps.onContactChanged(contact);
      }
    }
  }

  private async fetchGroups(): Promise<void> {
    const epoch = this.epoch;
    const startedAt = ++this.seq;
    const startedClock = this.deps.now();
    const raw = await this.deps.rpc.call('listGroups', undefined, wireGroups);
    if (epoch !== this.epoch) return;
    const resolve = this.resolveMember(raw);
    const before = new Map(this.groups);
    this.groups.clear();
    for (const g of raw) {
      const conv = this.toConversation(g, resolve);
      if (!conv) continue;
      // A group changed locally after this listing began is newer than it.
      const newer = this.changedSince(conv.id, startedAt) ? before.get(conv.id) : undefined;
      this.groups.set(conv.id, newer ?? conv);
    }
    // One this listing doesn't have but that was set after it began is a new group.
    for (const [id, conv] of before) {
      if (!this.groups.has(id) && this.changedSince(id, startedAt)) this.groups.set(id, conv);
    }
    this.groupsLoadedAt = startedClock;
    // New or changed groups (e.g. the groups sync landing right after
    // linking) are announced live, same as fetchContacts does for contacts.
    for (const conv of this.groups.values()) {
      const prev = before.get(conv.id);
      if (!prev || JSON.stringify(prev) !== JSON.stringify(conv)) {
        this.deps.onGroupChanged(conv);
      }
    }
  }
}
