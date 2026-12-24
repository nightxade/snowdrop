/**
 * One-time background import of a backend's whole history archive into the
 * repository, so search, jump-to-message and anything else repository-based
 * cover everything the account has — not just what the user has scrolled
 * through (HistoryService pages the rest on demand).
 *
 * Reuses the same conversion `HistoryService` uses for on-demand backfill
 * (`backend.fetchHistory`, which wraps the archive → domain `Message`
 * conversion in `core/backend/signal-cli/history/`): this service just walks
 * every conversation's pages to completion instead of stopping at the
 * window's edge, and writes them straight to the repository rather than a
 * message-store window.
 *
 * Capability: a backend only has something to import if it exposes
 * `getHistoryArchiveId` *and* that resolves to a non-null id (patched
 * signal-cli after a "transfer message history" link, with the archive
 * still loaded). This is the one place that decision is made; backends
 * without it (the demo, upstream signal-cli, a link with no transfer) are
 * never touched by this service. `fetchHistory` being present but the
 * archive id being null (upstream signal-cli, no archive) also counts as
 * nothing to import.
 *
 * Idempotency: every page is written with `repository.upsertMany(...,
 * {backfill: true, merge: mergeDuplicate})` — exactly how `HistoryService`'s
 * on-demand paging writes backfilled history. A message already stored
 * (seeded at startup, arrived live, or paged in on demand) is merged and
 * keeps its seq; only messages genuinely new to the repository get fresh,
 * older seqs. Re-running this service, or running it while the user scrolls
 * up in a conversation, can never duplicate a message — both paths write
 * through the same (serialised, per-repository) mutation path.
 *
 * Deleted messages: the archive keeps what the user deleted for themselves
 * (here or on another device), so a page is written without them (see
 * `DeletedMessages`, which also holds a delete the import had not reached yet).
 *
 * Resume: a small persisted record (per backend/account scope, so switching
 * accounts can't mix up cursors) tracks, per conversation, the oldest
 * archive cursor reached so far and whether that conversation is fully
 * walked, plus the archive id the record belongs to. A quit mid-import
 * resumes every conversation from its own cursor; a finished import
 * (`status: 'done'`) short-circuits on every later `start()` unless the
 * archive id has changed (a relink produced a new archive, whose cursors
 * mean something else entirely — the old record is discarded and a fresh
 * import begins). New conversations that appear while an import is running
 * are picked up by the same walk (see the fixed-point loop in `doRun`).
 *
 * Side effects: none in a chat that had nothing stored. This only calls `repository.upsertMany`,
 * never touches `stores.messages` / `stores.conversations`, and never emits anything
 * `SyncService`/`NotificationService` would treat as a new arrival — imported messages are history,
 * not events. The on-demand path still finds them: it checks the repository before ever calling the
 * backend. A chat that had messages (history after linking again) may get some among or after
 * them; `onStoredChanged` says so, for the sidebar, the unread count and a window on screen.
 *
 * Pausing: never runs while the session isn't `ready` yet, or is
 * `catchingUp` (SyncService's CatchUpTracker) — both read from the session
 * store, so a reconnect pauses an in-flight import the same way startup
 * does, and it resumes on its own once the condition clears.
 */
import type { ChatBackend } from '@/core/backend';
import { mergeDuplicate, type ConversationId, type Message } from '@/core/domain';
import type { Clock, Logger, Scheduler } from '@/core/lib';
import { createLogger, ignored } from '@/core/lib';
import {
  emptyRecord,
  isRecord,
  loadVersioned,
  saveVersioned,
  type KeyValueStorage,
  type MessageRepository,
  type VersionedSchema,
} from '@/core/persistence';
import { isDeletedRequest, isSynced, type Stores } from '@/core/stores';
import type { DeletedMessages } from './deletedMessages';
import type { PendingOpsBuffer } from './PendingOpsBuffer';
import { consoleReporter, type ErrorReporter } from './types';

const log = createLogger('history-import');

const SCHEMA_VERSION = 1;
/** Conversations per yield; "modest" on purpose — this is a background job, never urgent. */
const DEFAULT_PAGE_SIZE = 100;
const DEFAULT_YIELD_MS = 50;
/** Tries a conversation gets in one run before it is skipped and the rest go on. */
const MAX_ATTEMPTS = 3;
const DEFAULT_RETRY_MS = 2000;

/** A page that would be asked for again as it is: trying again cannot help, so it is not retried. */
class StuckArchiveError extends Error {}

interface StoredCursor {
  /** The oldest archive cursor reached so far for this conversation. */
  cursor?: string;
  /** True once the backend reports no more history before `cursor`. */
  done: boolean;
  /**
   * The chat had stored messages when its walk began: what is new may belong between them (history
   * that arrives after linking again), not below them all.
   */
  place?: true;
}

interface HistoryImportState {
  archiveId: string;
  status: 'importing' | 'done' | 'failed';
  conversations: Record<string, StoredCursor>;
  /** Messages written across this and any earlier (resumed) runs. */
  imported: number;
  startedAt: number;
  finishedAt?: number;
  error?: string;
}

function parseCursor(value: unknown): StoredCursor | null {
  if (!isRecord(value) || typeof value.done !== 'boolean') return null;
  if (value.cursor !== undefined && typeof value.cursor !== 'string') return null;
  return {
    done: value.done,
    ...(value.cursor !== undefined ? { cursor: value.cursor } : {}),
    ...(value.place === true ? { place: true as const } : {}),
  };
}

/** Exported for its test. */
export function parseState(data: unknown): HistoryImportState | null {
  if (!isRecord(data)) return null;
  const { archiveId, status, conversations, imported, startedAt, finishedAt, error } = data;
  if (typeof archiveId !== 'string' || !archiveId) return null;
  if (status !== 'importing' && status !== 'done' && status !== 'failed') return null;
  if (!isRecord(conversations) || typeof imported !== 'number' || typeof startedAt !== 'number')
    return null;
  const parsedConversations = emptyRecord<StoredCursor>();
  for (const [id, raw] of Object.entries(conversations)) {
    const cursor = parseCursor(raw);
    if (cursor) parsedConversations[id] = cursor;
  }
  return {
    archiveId,
    status,
    conversations: { ...parsedConversations },
    imported,
    startedAt,
    ...(typeof finishedAt === 'number' ? { finishedAt } : {}),
    ...(typeof error === 'string' ? { error } : {}),
  };
}

function schemaFor(key: string): VersionedSchema<HistoryImportState | null> {
  return { key, version: SCHEMA_VERSION, defaults: () => null, parse: parseState };
}

export interface HistoryImportServiceDeps {
  /** Only the capability check and the paging call this service actually needs. */
  backend: Pick<ChatBackend, 'capabilities' | 'getHistoryArchiveId' | 'fetchHistory'>;
  repository: MessageRepository;
  stores: Stores;
  /** Shared with SyncService: operations held for a message this import now brings in. */
  pendingOps?: PendingOpsBuffer;
  /** What the user deleted for themselves: the import never brings it back. */
  deleted?: DeletedMessages;
  storage: KeyValueStorage;
  /**
   * The import changed a chat that already had messages, which is what the app shows: `placed` are
   * the messages it put among or after the stored ones (empty once, when the chat is done).
   */
  onStoredChanged?: (id: ConversationId, placed: readonly Message[]) => void | Promise<void>;
  /**
   * The persisted record's scope (backend kind + account): callers already
   * compute this for spaces/local (`app/dataScope.ts`'s `scopeFor`); passed
   * in rather than imported so this stays an app-layer decision.
   */
  scope: () => string;
  clock: Clock;
  scheduler: Scheduler;
  onError?: ErrorReporter;
  /** Messages requested per backend page (default 100). */
  pageSize?: number;
  /** Delay between pages, so the walk never hogs the event loop (default 50ms). */
  yieldMs?: number;
  /** Wait before trying a failed conversation again (default 2s). */
  retryMs?: number;
  log?: Logger;
}

/** The persisted import record is `${HISTORY_IMPORT_KEY_PREFIX}:${scope}` (see `app/dataScope.ts`). */
export const HISTORY_IMPORT_KEY_PREFIX = 'snowdrop.historyImport';

export class HistoryImportService {
  private readonly pageSize: number;
  private readonly yieldMs: number;
  private readonly retryMs: number;
  private readonly onError: ErrorReporter;
  private readonly log: Logger;
  private running: Promise<void> | null = null;
  /** Which `epoch` the running run began in. */
  private runEpoch = 0;
  /**
   * Bumped by `reset()`. A run from an earlier epoch is over: it writes and saves nothing more
   * (checked after every await), and the next start begins from scratch.
   */
  private epoch = 0;
  private stopped = false;
  private wake: (() => void)[] = [];

  constructor(private readonly deps: HistoryImportServiceDeps) {
    this.pageSize = deps.pageSize ?? DEFAULT_PAGE_SIZE;
    this.yieldMs = deps.yieldMs ?? DEFAULT_YIELD_MS;
    this.retryMs = deps.retryMs ?? DEFAULT_RETRY_MS;
    this.onError = deps.onError ?? consoleReporter;
    this.log = deps.log ?? log;
  }

  /**
   * Starts (or resumes) the import if the backend has an archive and it
   * isn't already fully imported. Safe to call repeatedly — concurrent
   * calls share the same run, and a call once it has finished just resolves.
   */
  start(): Promise<void> {
    this.stopped = false;
    if (!this.running) return this.begin();
    // A run that a reset made stale is still unwinding: the new one starts after it, from scratch.
    if (this.runEpoch !== this.epoch) return this.begin(this.running);
    return this.running;
  }

  private begin(after?: Promise<void>): Promise<void> {
    const epoch = this.epoch;
    const started = after
      ? after
          .catch(ignored('the run before a reset reports its own outcome'))
          .then(() => this.doRun(epoch))
      : this.doRun(epoch);
    const run: Promise<void> = started.finally(() => {
      if (this.running === run) this.running = null;
    });
    this.running = run;
    this.runEpoch = epoch;
    return run;
  }

  /** Same as `start()`, named for Settings' "failed — Retry" action. */
  retry(): Promise<void> {
    return this.start();
  }

  /** Stops an in-flight run (app shutdown); resolves once it has unwound. */
  async stop(): Promise<void> {
    this.stopped = true;
    this.wakeAll();
    await (this.running ?? Promise.resolve()).catch(
      ignored('stop only waits for the run to finish; the run reports its own failure'),
    );
  }

  /**
   * "Clear history" wiped the repository: the archive is still on
   * signal-cli, so a finished import no longer reflects what's stored
   * locally. Drops the persisted record (next `start()` imports from
   * scratch) and resets the session indicator to idle.
   */
  reset(): void {
    this.epoch++;
    this.stopped = true;
    this.wakeAll();
    this.deps.storage.removeItem(this.key());
    this.publish(null);
  }

  private key(): string {
    return `${HISTORY_IMPORT_KEY_PREFIX}:${this.deps.scope()}`;
  }

  private loadState(): HistoryImportState | null {
    return loadVersioned(this.deps.storage, schemaFor(this.key()));
  }

  private saveState(state: HistoryImportState): void {
    saveVersioned(this.deps.storage, schemaFor(this.key()), state);
  }

  private wakeAll(): void {
    const waiters = this.wake.splice(0);
    for (const resolve of waiters) resolve();
  }

  /** Resolves once the session is ready and not catching up, or false if stopped first. */
  private async waitUntilRunnable(): Promise<boolean> {
    for (;;) {
      if (this.stopped) return false;
      const session = this.deps.stores.session.getState();
      if (isSynced(session.phase) && !session.catchingUp) return true;
      await new Promise<void>((resolve) => {
        // One way out, whichever fires first (a session change, or stop/reset):
        // it drops both the subscription and the wake entry.
        const done = (): void => {
          unsubscribe();
          const at = this.wake.indexOf(done);
          if (at !== -1) this.wake.splice(at, 1);
          resolve();
        };
        const unsubscribe = this.deps.stores.session.subscribe(done);
        this.wake.push(done);
      });
    }
  }

  private yield(ms: number = this.yieldMs): Promise<void> {
    return new Promise((resolve) => {
      this.deps.scheduler.setTimeout(resolve, ms);
    });
  }

  private async doRun(epoch: number): Promise<void> {
    if (!(await this.waitUntilRunnable()) || epoch !== this.epoch) return;

    const { features } = this.deps.backend.capabilities;
    if (!features.has('historyArchive') || !features.has('history')) {
      this.publish(null);
      return;
    }
    let archiveId: string | null;
    try {
      archiveId = (await this.deps.backend.getHistoryArchiveId()) ?? null;
    } catch (error) {
      if (epoch === this.epoch)
        this.onError(error, 'checking for an importable history archive failed');
      return;
    }
    if (epoch !== this.epoch) return;
    if (!archiveId) {
      this.publish(null);
      return;
    }
    // Bound explicitly: callers below invoke this as a bare function, which
    // would otherwise lose the adapter's `this` (it reads its own fields).
    const fetchHistory = this.deps.backend.fetchHistory.bind(this.deps.backend);

    let state = this.loadState();
    // A relink produced a brand new archive; the old record's cursors
    // belong to an archive that no longer exists.
    if (state && state.archiveId !== archiveId) state = null;
    if (state?.status === 'done') {
      this.publish(state);
      return;
    }
    state ??= {
      archiveId,
      status: 'importing',
      conversations: {},
      imported: 0,
      startedAt: this.deps.clock.now(),
    };
    state.status = 'importing';
    delete state.error;
    this.saveState(state);
    this.publish(state);

    // Conversations that used up their tries this run: skipped, reported at the end, and tried
    // again by the next start (`retry()`).
    const failed = new Map<ConversationId, unknown>();
    try {
      for (;;) {
        if (!(await this.waitUntilRunnable()) || epoch !== this.epoch) return;
        // Re-read conversation ids on every round: a chat that only shows up
        // in the archive (or one that arrives mid-import) still gets walked.
        const ids = Object.keys(this.deps.stores.conversations.getState().byId) as ConversationId[];
        // Requests the user deleted are out of the list, but a later message
        // from the sender would list them again: count them as done now, so
        // that never pulls their old archived history back in.
        for (const id of Object.keys(this.deps.stores.local.getState().deletedChats)) {
          if (!state.conversations[id]?.done) state.conversations[id] = { done: true };
        }
        const next = ids.find((id) => !state.conversations[id]?.done && !failed.has(id));
        if (next === undefined) break;
        // One conversation fully, to completion, before moving to the next —
        // simpler to resume correctly than interleaving pages across chats.
        let attempts = 0;
        while (!state.conversations[next]?.done) {
          if (!(await this.waitUntilRunnable()) || epoch !== this.epoch) return;
          try {
            if (!(await this.importConversation(next, state, fetchHistory, epoch))) return;
            attempts = 0;
          } catch (error) {
            if (epoch !== this.epoch) return;
            if (error instanceof StuckArchiveError || ++attempts >= MAX_ATTEMPTS) {
              failed.set(next, error);
              this.onError(error, 'history import of a chat failed');
              break;
            }
            await this.yield(this.retryMs);
          }
        }
      }
      if (epoch !== this.epoch) return;
      if (failed.size > 0) {
        const [first] = failed.values();
        state.status = 'failed';
        state.error = `${failed.size} ${failed.size === 1 ? 'chat' : 'chats'} could not be imported: ${
          first instanceof Error ? first.message : String(first)
        }`;
        this.saveState(state);
        this.publish(state);
        return;
      }
      state.status = 'done';
      state.finishedAt = this.deps.clock.now();
      this.saveState(state);
      this.publish(state);
      this.log.info('history import finished', {
        imported: state.imported,
        conversations: Object.keys(state.conversations).length,
        ms: state.finishedAt - state.startedAt,
      });
    } catch (error) {
      if (epoch !== this.epoch) return;
      state.status = 'failed';
      state.error = error instanceof Error ? error.message : String(error);
      this.saveState(state);
      this.publish(state);
      this.onError(error, 'history import failed');
    }
  }

  private async importConversation(
    id: ConversationId,
    state: HistoryImportState,
    fetchHistory: HistoryImportServiceDeps['backend']['fetchHistory'],
    epoch: number,
  ): Promise<boolean> {
    // A request deleted since this conversation was picked (or mid-page) must
    // stay deleted: nothing from the archive goes back into the repository,
    // and it counts as done so a later message from the sender doesn't make
    // the import walk its old history back in either.
    if (isDeletedRequest(this.deps.stores, id)) {
      state.conversations[id] = { done: true };
      this.saveState(state);
      return true;
    }
    const cursor = state.conversations[id]?.cursor;
    const place =
      cursor === undefined
        ? (await this.deps.repository.count(id)) > 0
        : state.conversations[id]?.place === true;
    const page = await fetchHistory(id, {
      limit: this.pageSize,
      ...(cursor !== undefined ? { beforeCursor: cursor } : {}),
    });
    // A reset during the fetch: this page belongs to a history that was cleared.
    if (epoch !== this.epoch) return false;
    // Checked again after the (slow) fetch: the user may have deleted it meanwhile.
    if (isDeletedRequest(this.deps.stores, id)) {
      state.conversations[id] = { done: true };
      this.saveState(state);
      return true;
    }
    // The cursor below still follows the whole page; only what is written leaves the deleted out.
    const archived = this.deps.deleted?.keep(page.messages) ?? page.messages;
    const unread = new Set(archived.filter((m) => m.phoneUnread).map((m) => m.id));
    const unflagged = archived.map(({ phoneUnread: _phoneUnread, ...m }) => m);
    const held = this.deps.pendingOps?.applyTo(unflagged, this.deps.clock.now());
    let placed: readonly Message[] = [];
    let stored: Message[];
    try {
      stored = await this.deps.repository.upsertMany(held?.messages ?? unflagged, {
        backfill: true,
        merge: mergeDuplicate,
        ...(place
          ? {
              place: (messages: readonly Message[]) => {
                placed = messages.map((m) => (unread.has(m.id) ? { ...m, phoneUnread: true } : m));
              },
            }
          : {}),
      });
    } catch (error) {
      held?.restore();
      throw error;
    }
    if (epoch !== this.epoch) return false;
    state.imported += stored.length;
    const oldest = page.messages[0];
    if (oldest && page.hasMoreBefore && !oldest.historyCursor)
      // Every archive-origin message carries a cursor; without one, the next
      // page request would repeat this one forever instead of advancing.
      throw new Error('History import got an archive page with no cursor to resume from');
    if (oldest && page.hasMoreBefore && cursor !== undefined && oldest.historyCursor === cursor)
      // The page starts where the last one did: asking again would return it again, forever.
      throw new StuckArchiveError('History import got an archive page that does not move back');
    state.conversations[id] = oldest
      ? {
          done: !page.hasMoreBefore,
          ...(oldest.historyCursor ? { cursor: oldest.historyCursor } : {}),
          ...(place && page.hasMoreBefore ? { place: true as const } : {}),
        }
      : { done: true };
    if (placed.length > 0) await this.deps.onStoredChanged?.(id, placed);
    if (place && state.conversations[id].done) await this.deps.onStoredChanged?.(id, []);
    this.saveState(state);
    this.publish(state);
    await this.yield();
    return true;
  }

  private publish(state: HistoryImportState | null): void {
    if (!state) {
      this.deps.stores.session
        .getState()
        .setHistoryImport({ status: 'idle', percent: 0, imported: 0, error: null });
      return;
    }
    const total = Object.keys(this.deps.stores.conversations.getState().byId).length;
    const completed = Object.values(state.conversations).filter((c) => c.done).length;
    const percent =
      state.status === 'done'
        ? 100
        : total === 0
          ? 0
          : Math.min(99, Math.round((completed / total) * 100));
    this.deps.stores.session.getState().setHistoryImport({
      status: state.status,
      percent,
      imported: state.imported,
      error: state.error ?? null,
    });
  }
}
