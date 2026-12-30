/**
 * Pages conversation history into the messages store.
 *
 * The repository is the source of truth; backends that keep server-side
 * history backfill it when local history runs out.
 * Windows can be anchored to the present or detached around an older message
 * (search results, reply jumps); see MessagesStore.
 *
 * Concurrency, per conversation:
 * - Paging (`loadOlder`/`loadNewer`) coalesces with an in-flight page load.
 * - A jump (`jumpTo`/`jumpToPresent`, and so `open`) always runs: it bumps a
 *   generation token that supersedes whatever is in flight, whose results are
 *   then discarded instead of overwriting the newer window.
 * - Whenever a load leaves the window anchored to the present, it catches up
 *   on messages stored while it was loading (the live path skips windows that
 *   aren't loaded yet), so nothing that arrives mid-load is lost.
 */
import type { ChatBackend } from '@/core/backend';
import {
  hasLegacyHistorySticker,
  mergeDuplicate,
  upgradeHistorySticker,
  type ConversationId,
  type Message,
  type MessageId,
} from '@/core/domain';
import type { MessageRepository } from '@/core/persistence';
import { systemClock, type Clock } from '@/core/lib';
import { acceptForOutgoing, isDeletedRequest, type Stores } from '@/core/stores';
import type { DeletedMessages } from './deletedMessages';
import type { PendingOpsBuffer } from './PendingOpsBuffer';
import { consoleReporter, type ErrorReporter } from './types';

export interface HistoryServiceDeps {
  backend: ChatBackend;
  repository: MessageRepository;
  stores: Stores;
  /** Shared with SyncService: reactions, edits and deletes held for a message that backfill now brings in. */
  pendingOps?: PendingOpsBuffer;
  /** What the user deleted for themselves: an archive page never brings it back. */
  deleted?: DeletedMessages;
  clock?: Clock;
  /**
   * Asked to purge when a read brings up a message already past its expiry
   * (after a restart, before the next purge ran): the message is left out of
   * what the list is given, and the purge removes it everywhere else.
   */
  purgePastDue?: () => void;
  pageSize?: number;
  /** See `MAX_OPEN_CONVERSATIONS`. */
  maxOpenConversations?: number;
  onError?: ErrorReporter;
}

type IsCurrent = () => boolean;

/**
 * Default cap on how many conversations' windows `open()` keeps resident at
 * once. Each window holds up to `WINDOW_CAP`
 * (messages.ts) messages, and nothing ever closed one — opening every chat
 * a long-lived session ever visits kept all of them in memory forever. 8
 * comfortably covers normal back-and-forth between a handful of recently
 * active chats without the window being closed and reloaded on every click.
 */
export const MAX_OPEN_CONVERSATIONS = 8;

export class HistoryService {
  private readonly pageSize: number;
  private readonly maxOpenConversations: number;
  private readonly onError: ErrorReporter;
  private readonly generation = new Map<ConversationId, number>();
  private readonly paging = new Map<ConversationId, Promise<void>>();
  private readonly jumping = new Map<ConversationId, Promise<void>>();
  private readonly active = new Map<ConversationId, number>();
  /** Legacy stickers already tried this session, so an unfixable row isn't re-asked on every page. */
  private readonly upgradeTried = new Set<MessageId>();
  /** Most-recently-opened last; see `touch`. */
  private readonly recentlyOpened: ConversationId[] = [];

  constructor(private readonly deps: HistoryServiceDeps) {
    this.pageSize = deps.pageSize ?? 50;
    this.maxOpenConversations = deps.maxOpenConversations ?? MAX_OPEN_CONVERSATIONS;
    this.onError = deps.onError ?? consoleReporter;
  }

  /**
   * Opening a conversation: snapshots the read cursor for the "new messages"
   * divider (so auto-mark-read doesn't move it), loads the newest page, and
   * marks it most-recently-opened — closing whichever conversation's window
   * has gone longest unopened, if that pushes the open count past the cap.
   */
  async open(conversationId: ConversationId): Promise<void> {
    this.touch(conversationId);
    this.snapshotUnreadMarker(conversationId);
    await this.ensureLoaded(conversationId);
  }

  /**
   * The "new messages" divider's marker for this visit: the read cursor as it is now. Also taken the
   * moment the chat is selected (createSnowdrop), before the message list's first render picks where
   * to open; `open` runs from an effect after that render, too late for it.
   */
  snapshotUnreadMarker(conversationId: ConversationId): void {
    const cursor = this.deps.stores.conversations.getState().readCursors[conversationId];
    this.deps.stores.ui.getState().setUnreadMarker(conversationId, cursor ?? null);
  }

  /** Bumps `conversationId` to most-recently-opened, evicting past the cap. */
  private touch(conversationId: ConversationId): void {
    const at = this.recentlyOpened.indexOf(conversationId);
    if (at !== -1) this.recentlyOpened.splice(at, 1);
    this.recentlyOpened.push(conversationId);
    while (this.recentlyOpened.length > this.maxOpenConversations) {
      const evicted = this.recentlyOpened.shift();
      if (evicted !== undefined) this.closeWindow(evicted);
    }
  }

  /**
   * Drops a conversation's window and this service's own bookkeeping for
   * it. Safe even with a load in flight: the generation is bumped, never
   * reset, so any in-flight `isCurrent` check for this conversation is false,
   * and stays false when the conversation is opened again (generations only
   * go up), so a load that resolves after this discards its result instead of
   * resurrecting the window (see `track`).
   */
  private closeWindow(conversationId: ConversationId): void {
    this.deps.stores.messages.getState().closeWindow(conversationId);
    this.generation.set(conversationId, (this.generation.get(conversationId) ?? 0) + 1);
    this.paging.delete(conversationId);
    this.jumping.delete(conversationId);
    // `active` is kept: every load decrements its own count when it ends, so a stale one
    // finishing after a reopen doesn't clear the new load's loading flag.
  }

  /** Reads a loaded window that shows the present again: history may have been placed inside it. */
  reload(conversationId: ConversationId): Promise<void> {
    const window = this.deps.stores.messages.getState().windows[conversationId];
    if (!window?.loaded || !window.anchoredToPresent) return Promise.resolve();
    return this.jumpToPresent(conversationId);
  }

  /** Loads the newest page if the conversation hasn't been loaded (or isn't loading) yet. */
  ensureLoaded(conversationId: ConversationId): Promise<void> {
    const window = this.deps.stores.messages.getState().windows[conversationId];
    if (window?.loaded) return Promise.resolve();
    return this.jumping.get(conversationId) ?? this.jumpToPresent(conversationId);
  }

  /** Replaces the window with the newest page (re-anchors to the present). */
  jumpToPresent(conversationId: ConversationId): Promise<void> {
    return this.jump(conversationId, async (isCurrent) => {
      const { messages, hasMoreBefore } = await this.olderPage(conversationId, undefined);
      if (!isCurrent()) return;
      this.deps.stores.messages
        .getState()
        .replaceWindow(conversationId, messages, { hasMoreBefore, hasMoreAfter: false });
      await this.catchUp(conversationId, isCurrent);
    });
  }

  /**
   * Replaces the window with the history around one message (search result,
   * quote click). Resolves false if the message isn't in local history.
   */
  async jumpTo(conversationId: ConversationId, id: MessageId): Promise<boolean> {
    const found = await this.deps.repository.get(id);
    const [target] = this.dropPastDue(found ? [found] : []);
    if (target?.seq === undefined || target.conversationId !== conversationId) return false;
    const seq = target.seq;
    const half = Math.ceil(this.pageSize / 2);
    let applied = false;
    await this.jump(conversationId, async (isCurrent) => {
      const [before, after] = await Promise.all([
        this.readPage(conversationId, { before: seq, limit: half }),
        this.readPage(conversationId, { after: seq, limit: half }),
      ]);
      if (!isCurrent()) return;
      const hasMoreAfter = after.full;
      this.deps.stores.messages
        .getState()
        .replaceWindow(conversationId, [...before.messages, target, ...after.messages], {
          hasMoreBefore: before.full || this.deps.backend.capabilities.features.has('history'),
          hasMoreAfter,
        });
      applied = true;
      if (!hasMoreAfter) await this.catchUp(conversationId, isCurrent);
    });
    return applied;
  }

  /**
   * Jumps to the first message after a read position that someone else sent
   * (the "N new messages" bar when the divider isn't loaded). Resolves with
   * its id, or null if there is none.
   */
  async jumpToFirstUnread(
    conversationId: ConversationId,
    afterSeq: number,
    selfId: string | null,
  ): Promise<MessageId | null> {
    const { messages: page } = await this.readPage(conversationId, {
      after: afterSeq,
      limit: this.pageSize,
    });
    const first =
      page.find((m) => m.authorId !== selfId && m.kind === 'normal' && !m.deleted) ?? page[0];
    if (!first) return null;
    return (await this.jumpTo(conversationId, first.id)) ? first.id : null;
  }

  /**
   * The first message of the conversation as far as it is stored here, loaded or not: `jumpTo` goes
   * there without the ones in between. Null if there is none.
   */
  async firstMessage(conversationId: ConversationId): Promise<MessageId | null> {
    const { messages } = await this.readPage(conversationId, {
      after: Number.NEGATIVE_INFINITY,
      limit: this.pageSize,
    });
    return (messages.find((m) => m.kind === 'normal') ?? messages[0])?.id ?? null;
  }

  /** Loads the page before the oldest loaded message. */
  loadOlder(conversationId: ConversationId): Promise<void> {
    const window = this.deps.stores.messages.getState().windows[conversationId];
    if (!window?.loaded) return this.ensureLoaded(conversationId);
    if (!window.hasMoreBefore) return Promise.resolve();
    return this.page(conversationId, async (isCurrent) => {
      const oldest = this.edge(conversationId, 'oldest');
      const { messages, hasMoreBefore } = await this.olderPage(conversationId, oldest);
      if (!isCurrent()) return;
      this.deps.stores.messages.getState().prependPage(conversationId, messages, hasMoreBefore);
    });
  }

  /** Loads the page after the newest loaded message (detached windows only). */
  loadNewer(conversationId: ConversationId): Promise<void> {
    const window = this.deps.stores.messages.getState().windows[conversationId];
    if (!window?.loaded || window.anchoredToPresent) return Promise.resolve();
    const newest = this.edge(conversationId, 'newest');
    if (newest?.seq === undefined) return this.jumpToPresent(conversationId);
    return this.page(conversationId, async (isCurrent) => {
      const after = this.edge(conversationId, 'newest')?.seq ?? newest.seq ?? 0;
      const { messages, full: hasMoreAfter } = await this.readPage(conversationId, {
        after,
        limit: this.pageSize,
      });
      if (!isCurrent()) return;
      this.deps.stores.messages.getState().appendPage(conversationId, messages, hasMoreAfter);
      if (!hasMoreAfter) await this.catchUp(conversationId, isCurrent);
    });
  }

  /**
   * After a load leaves the window anchored, pulls in anything stored since
   * the page was read. Repeats until the repository has nothing newer.
   */
  private async catchUp(conversationId: ConversationId, isCurrent: IsCurrent): Promise<void> {
    for (;;) {
      const w = this.deps.stores.messages.getState().windows[conversationId];
      if (!w?.anchoredToPresent || !isCurrent()) return;
      const after = this.edge(conversationId, 'newest')?.seq ?? Number.NEGATIVE_INFINITY;
      const { messages: newer, full } = await this.readPage(conversationId, {
        after,
        limit: this.pageSize,
      });
      if (!isCurrent()) return;
      const fresh = newer.filter(
        (m) =>
          !(m.id in (this.deps.stores.messages.getState().windows[conversationId]?.byId ?? {})),
      );
      if (fresh.length === 0) return;
      this.deps.stores.messages.getState().appendPage(conversationId, fresh, false);
      if (!full) return;
    }
  }

  private edge(conversationId: ConversationId, which: 'oldest' | 'newest'): Message | undefined {
    const w = this.deps.stores.messages.getState().windows[conversationId];
    if (!w) return undefined;
    // Optimistic rows sit at the edge with reserved seqs; they're still valid bounds.
    const id = which === 'oldest' ? w.ids[0] : w.ids.at(-1);
    return id === undefined ? undefined : w.byId[id];
  }

  /** A jump supersedes every in-flight load for the conversation. */
  private jump(
    conversationId: ConversationId,
    fn: (isCurrent: IsCurrent) => Promise<void>,
  ): Promise<void> {
    const generation = (this.generation.get(conversationId) ?? 0) + 1;
    this.generation.set(conversationId, generation);
    // Later page requests must not coalesce into a superseded load.
    this.paging.delete(conversationId);
    const run = this.track(conversationId, generation, fn);
    this.jumping.set(conversationId, run);
    void run.finally(() => {
      if (this.jumping.get(conversationId) === run) this.jumping.delete(conversationId);
    });
    return run;
  }

  /** Page loads coalesce with an in-flight page load of the same generation. */
  private page(
    conversationId: ConversationId,
    fn: (isCurrent: IsCurrent) => Promise<void>,
  ): Promise<void> {
    const existing = this.paging.get(conversationId);
    if (existing) return existing;
    const run = this.track(conversationId, this.generation.get(conversationId) ?? 0, fn);
    this.paging.set(conversationId, run);
    void run.finally(() => {
      if (this.paging.get(conversationId) === run) this.paging.delete(conversationId);
    });
    return run;
  }

  /** Runs a load with error reporting and a loading flag that covers overlapping loads. */
  private track(
    conversationId: ConversationId,
    generation: number,
    fn: (isCurrent: IsCurrent) => Promise<void>,
  ): Promise<void> {
    const isCurrent: IsCurrent = () => (this.generation.get(conversationId) ?? 0) === generation;
    this.active.set(conversationId, (this.active.get(conversationId) ?? 0) + 1);
    this.deps.stores.messages.getState().setLoading(conversationId, true);
    return fn(isCurrent)
      .catch((error: unknown) => {
        this.onError(error, 'loading history failed');
      })
      .finally(() => {
        const remaining = (this.active.get(conversationId) ?? 1) - 1;
        this.active.set(conversationId, remaining);
        if (remaining === 0) this.deps.stores.messages.getState().setLoading(conversationId, false);
      });
  }

  /** A page older than `oldest` (or the newest page), backfilling from the backend if needed. */
  private async olderPage(
    conversationId: ConversationId,
    oldest: Message | undefined,
  ): Promise<{ messages: Message[]; hasMoreBefore: boolean }> {
    const { repository, backend } = this.deps;
    const limit = this.pageSize;
    const { messages: local, full } = await this.readPage(
      conversationId,
      oldest?.seq === undefined ? { limit } : { before: oldest.seq, limit },
    );
    if (full) return { messages: local, hasMoreBefore: true };
    if (!backend.capabilities.features.has('history'))
      return { messages: local, hasMoreBefore: false };
    // A deleted request stays deleted: no backfill brings it back.
    if (isDeletedRequest(this.deps.stores, conversationId))
      return { messages: local, hasMoreBefore: false };

    // Local history ran out: backfill from the backend, older than what we have.
    let boundary = local[0] ?? oldest;
    const wanted = limit - local.length;
    for (;;) {
      const remote = await backend.fetchHistory(
        conversationId,
        boundary === undefined
          ? { limit: wanted }
          : {
              before: boundary.sentAt,
              beforeId: boundary.id,
              ...(boundary.historyCursor ? { beforeCursor: boundary.historyCursor } : {}),
              limit: wanted,
            },
      );
      // Checked again after the (slow) fetch: the user may have deleted it meanwhile.
      if (isDeletedRequest(this.deps.stores, conversationId))
        return { messages: local, hasMoreBefore: false };
      // What the user deleted is not brought back. A page that was nothing but
      // deleted messages is not the end: the next one is asked for.
      const archived = this.deps.deleted?.keep(remote.messages) ?? remote.messages;
      const first = remote.messages[0];
      if (archived.length === 0 && remote.hasMoreBefore && first) {
        const cleared = this.deps.deleted?.clearedUpTo(conversationId);
        const newest = remote.messages.at(-1);
        if (cleared !== undefined && newest !== undefined && newest.sentAt <= cleared)
          return { messages: local, hasMoreBefore: false };
        boundary = first;
        continue;
      }
      const now = (this.deps.clock ?? systemClock).now();
      const held = this.deps.pendingOps?.applyTo(archived, now);
      let stored: Message[];
      try {
        stored = await repository.upsertMany(held?.messages ?? archived, {
          backfill: true,
          merge: mergeDuplicate,
        });
      } catch (error) {
        held?.restore();
        throw error;
      }
      acceptForOutgoing(this.deps.stores, stored);
      // History never shows a message past its expiry, whichever path brought it in.
      return {
        messages: [...this.dropPastDue(stored), ...local],
        hasMoreBefore: remote.hasMoreBefore,
      };
    }
  }

  /**
   * One page from the repository, brought up to date, without the messages
   * already past their expiry. `full` is whether the repository filled the
   * page (so there may be more), counted before anything was left out.
   */
  private async readPage(
    conversationId: ConversationId,
    query: { before?: number; after?: number; limit: number },
  ): Promise<{ messages: Message[]; full: boolean }> {
    const raw = await this.deps.repository.page(conversationId, query);
    const messages = this.dropPastDue(await this.upgradeLegacyStickers(raw));
    return { messages, full: raw.length === query.limit };
  }

  /** Leaves out the messages whose time is up, and has them purged. */
  private dropPastDue(messages: Message[]): Message[] {
    const now = (this.deps.clock ?? systemClock).now();
    const live = messages.filter((m) => m.expiresAt === undefined || m.expiresAt > now);
    if (live.length !== messages.length) this.deps.purgePastDue?.();
    return live;
  }

  /**
   * Brings history rows stored before stickers had their own field up to
   * the current shape, as they are read back from the repository (so only
   * the rows actually being shown are ever looked at: an in-memory check of
   * the page, no scan). Each candidate is re-mapped from the archive via its
   * own `historyCursor`, and only the sticker content is swapped in, inside
   * the repository's own read-modify-write (`upgradeHistorySticker`), so
   * reactions, receipts, read state and the seq stay exactly as stored. A
   * row the archive can't supply (gone, expired, another archive) or any
   * failure leaves the row untouched, and is not retried this session.
   */
  private async upgradeLegacyStickers(messages: Message[]): Promise<Message[]> {
    const { backend, repository } = this.deps;
    if (!backend.capabilities.features.has('historyArchive')) return messages;
    const candidates = messages.filter(
      (m) => hasLegacyHistorySticker(m) && !this.upgradeTried.has(m.id),
    );
    if (candidates.length === 0) return messages;
    for (const m of candidates) this.upgradeTried.add(m.id);
    try {
      const upgraded = new Map<MessageId, Message>();
      for (const remapped of await backend.remapHistoryMessages(candidates)) {
        if (remapped.sticker === undefined) continue;
        const stored = await repository.update(remapped.id, (existing) =>
          upgradeHistorySticker(existing, remapped),
        );
        if (stored) upgraded.set(stored.id, stored);
      }
      return upgraded.size === 0 ? messages : messages.map((m) => upgraded.get(m.id) ?? m);
    } catch (error) {
      this.onError(error, 'upgrading history stickers failed');
      return messages;
    }
  }
}
