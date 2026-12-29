/**
 * The sync engine: backend events → repository + stores.
 *
 * Invariants:
 * - Events are processed strictly in arrival order through one queue, so an
 *   edit can never overtake the message it edits.
 * - The queue is gated on the initial sync: anything the backend delivers
 *   while we're still loading contacts/history (e.g. envelopes queued while
 *   the app was closed) is processed afterwards, against real read cursors,
 *   and therefore shows up as unread.
 * - start()/stop() are idempotent and restartable; a failed start leaves no
 *   subscriptions behind.
 * The UI only ever reads stores; it never subscribes to the backend.
 */
import type { BackendEvents, ChatBackend, PhonePrivacyPatch, ProfileUpdate } from '@/core/backend';
import { serverReceivedAt } from '@/core/backend';
import {
  advanceStatus,
  applyDelete,
  applyEdit,
  isTooOldToEdit,
  applyPollTerminate,
  applyPollVote,
  reactTo,
  applyRecipientReceipt,
  mergeDuplicate,
  mergeReceipts,
  isPendingMessageId,
  messageId,
  pinnedText,
  pollEndedText,
  systemMessageId,
  type Contact,
  type Conversation,
  type ConversationId,
  type Message,
  type MessageId,
  type MessageStatus,
} from '@/core/domain';
import {
  AppError,
  createLogger,
  Emitter,
  isReactionEmoji,
  stripBidiControls,
  type Cancel,
  type Clock,
  type ErrorKind,
  type Scheduler,
  type Unsubscribe,
  toAppError,
  ignored,
} from '@/core/lib';
import {
  latestPreviewMessage,
  latestRealMessage,
  type MessageRepository,
} from '@/core/persistence';
import { contactChangeLines } from './contactChangeLines';
import { ConversationDirectory } from './ConversationDirectory';
import { ExpiryService } from './ExpiryService';
import {
  acceptForOutgoing,
  isDeletedRequest,
  UNKNOWN_PHONE_PRIVACY,
  uiSelectors,
  UNKNOWN_CONTACT_NAME,
  type Stores,
} from '@/core/stores';
import { CatchUpTracker, SIGNALLED_CATCH_UP_CEILING_MS } from './CatchUpTracker';
import { PendingOpsBuffer, PENDING_OPS_MAX, PENDING_OPS_TTL_MS } from './PendingOpsBuffer';
import { ReactionWatch } from './ReactionWatch';
import { PhonePrivacyService } from './PhonePrivacyService';
import { ProfileService } from './ProfileService';
import { DeleteSyncService } from './DeleteSyncService';
import type { DeletedMessages } from './deletedMessages';
import { ReadStateService } from './ReadStateService';
import { ReceiptBuffer } from './ReceiptBuffer';
import type { PostConnectRunner } from './PostConnect';
import { consoleReporter, type ErrorReporter } from './types';
import { followPreview } from './sidebarPreview';

export interface SyncServiceDeps {
  backend: ChatBackend;
  repository: MessageRepository;
  stores: Stores;
  clock: Clock;
  scheduler: Scheduler;
  /** Shared with SendService so early receipts reach reconciled sends. */
  receipts?: ReceiptBuffer;
  /** Shared with SendService so ops that beat their target message aren't lost. */
  pendingOps?: PendingOpsBuffer;
  /** Shared with SendService: told when a reaction is taken back. */
  reactionWatch?: ReactionWatch;
  /**
   * Read state (marking read, receipts, read syncs, unread recount). Built here
   * when not given; `createSnowdrop` builds it so others can share it.
   */
  readState?: ReadStateService;
  /** The phone's privacy settings. Built here when not given; `createSnowdrop` builds it so Settings can use it. */
  phonePrivacy?: PhonePrivacyService;
  /** The user's own profile. Built here when not given. */
  profile?: ProfileService;
  /** Disappearing messages. Built here when not given. */
  expiry?: ExpiryService;
  /** Messages that left the app for good: what the backend keeps of their attachments is dropped (`AttachmentCleanup`). */
  releaseAttachments?: (messages: readonly Message[]) => void;

  /**
   * What the user deleted for themselves, which the history archive still holds: remembered
   * from a delete made on another device, and kept out of the first-sight seed. Without it
   * nothing is remembered.
   */
  deleted?: DeletedMessages;
  /** Which conversations are listed. Built here when not given. */
  directory?: ConversationDirectory;
  /**
   * What an answer given on the phone does here (MessageRequestService, which
   * is built after this and so is passed as a function). Without it the events are ignored.
   */
  onRequestAnswered?: (e: BackendEvents['messageRequestResponse']) => Promise<void>;
  /** Likewise for a safety number marked on the phone (IdentityService). */
  onVerificationSynced?: (e: BackendEvents['identityVerified']) => Promise<void>;
  onError?: ErrorReporter;
  /** What the app showed last, for a start with a refused account. */
  snapshot?: { restore(): boolean };
  /** The app's steps for after a successful connect (see PostConnect); run after every one. */
  postConnect?: PostConnectRunner;
  /** Newest messages copied from backend history per conversation on first sync. */
  seedPageSize?: number;
  /** How often expired (disappearing) messages are purged. */
  purgeIntervalMs?: number;
  /** Jitter for the reconnect delay (0 up to 1); tests pass a fixed one. */
  random?: () => number;
}

export interface SyncEvents {
  /** A *new* message (incoming or synced), after it has been stored and applied. */
  message: Message;
  /**
   * The same moment, with how the message arrived: `live` is false for
   * messages parked during the initial sync (delivered while the app was
   * closed) and replayed once it completed. Plugins' `onMessage` uses it.
   */
  messageArrived: { message: Message; live: boolean; serverAt?: number };
  /**
   * News about a poll, once it has been applied: `vote` is someone else's
   * new answer (with at least one choice) on a poll the user created; `end`
   * is someone else ending their poll. `message` is the poll as it now
   * stands. `live` is false when it was parked behind the initial sync.
   */
  pollActivity: {
    kind: 'vote' | 'end';
    message: Message;
    actorId: string;
    live: boolean;
    serverAt?: number;
  };
  /**
   * Someone else reacted to a message the user sent, once it has been applied:
   * `react` is a new reaction (replacing that person's earlier one, if any),
   * `unreact` is one taken back. `message` is the target as it now stands and
   * `emoji` the reaction that arrived or went. `at` is when the reaction was sent;
   * `live` is false when it was parked behind the initial sync.
   */
  reactionActivity: {
    kind: 'react' | 'unreact';
    message: Message;
    actorId: string;
    emoji: string;
    at: number;
    live: boolean;
    serverAt?: number;
  };
  /** A message was deleted for everyone or expired: what announced it (a notification) no longer applies. */
  messageRemoved: { message: Message };
}

const RECEIPT_STATUS: Record<BackendEvents['receipt']['type'], MessageStatus> = {
  delivered: 'delivered',
  read: 'read',
  viewed: 'read',
};

/** How long `stop()` waits for post-connect steps that are still running. */
const POST_READY_STOP_WAIT_MS = 2_000;

const log = createLogger('sync');

/**
 * Error kinds that mean "an expected first-run/setup state", not a real
 * failure: the UI routes to its own screen for each of these (link flow,
 * account prompt, install prompt, unlock screen) rather than showing an
 * error. Logged once, at info — not at error, and not from every place that
 * happens to observe the same rejection (see `wasConnectionErrorReported`).
 */
const SETUP_STATE_MESSAGES: Partial<Record<ErrorKind, string>> = {
  'not-installed': "signal-cli isn't installed yet (first run)",
  'no-account': 'no linked account yet; showing the link screen',
  'account-required': 'signal-cli needs an account number; showing the setup screen',
  'account-refused': 'Signal refused this computer; offering to link it again',
  'storage-locked': 'local storage is locked; showing the unlock screen',
};

/**
 * `account-unavailable` means the backend already tried a bounded backoff
 * itself (restarting signal-cli a few times) and still couldn't load a
 * previously-linked account — never routed to the link screen, so this is
 * the steady-state fallback: keep retrying the whole connect on this
 * interval, same as if the user kept pressing the connection banner's Retry.
 */
const ACCOUNT_UNAVAILABLE_RETRY_MS = 60_000;

/**
 * When the connection fails (the daemon is not there at start-up, or the event stream gave up),
 * Snowdrop tries again by itself: after 2 s, then twice as long each time, never more than 60 s
 * apart, each wait shortened by up to 10% at random so many windows do not knock together. A
 * success starts the sequence over, and so does the banner's Retry (which also tries at once).
 */
const RECONNECT_FIRST_MS = 2_000;
const RECONNECT_MAX_MS = 60_000;
const RECONNECT_JITTER = 0.1;

/**
 * The failures worth trying again on their own: the daemon is not answering (yet) or the
 * stream broke. Anything that needs the user (no account, no signal-cli, a locked store, a
 * wrong key, a refused connection setting) is left to them, and `account-unavailable` has its own
 * slower retry above.
 */
const RECONNECT_KINDS: ReadonlySet<ErrorKind> = new Set<ErrorKind>([
  'unreachable',
  'timeout',
  'connection-lost',
  'internal',
  'io',
]);

/**
 * Tags a connect/initial-sync failure once `doStart` has logged and stored
 * it, so other places that see the very same rejection bubble through
 * (e.g. `createSnowdrop`'s `start()`, re-thrown up to callers in
 * `src/app/App.tsx`) know not to log it again. A `WeakSet` rather than a
 * property on the error itself: nothing about the error's own shape changes.
 */
const reportedConnectionErrors = new WeakSet<object>();

function markConnectionErrorReported(error: unknown): void {
  if (typeof error === 'object' && error !== null) reportedConnectionErrors.add(error);
}

/** True if `error` is a connect/initial-sync failure {@link SyncService} already logged. */
export function wasConnectionErrorReported(error: unknown): boolean {
  return typeof error === 'object' && error !== null && reportedConnectionErrors.has(error);
}

export class SyncService {
  private readonly events = new Emitter<SyncEvents>();
  private readonly receipts: ReceiptBuffer;
  private readonly pendingOps: PendingOpsBuffer;
  private readonly reactionWatch: ReactionWatch;
  private readonly readState: ReadStateService;
  private readonly phonePrivacy: PhonePrivacyService;
  private readonly profile: ProfileService;
  private readonly deleteSync: DeleteSyncService;
  private readonly expiry: ExpiryService;
  private readonly directory: ConversationDirectory;
  private readonly onError: ErrorReporter;
  private unsubscribers: Unsubscribe[] = [];
  /**
   * The second of two serial queues in series (the first is the backend
   * adapter's; see the ordering contract at `SignalCliBackend.enqueue`). It
   * applies what the adapter emitted, in the order emitted, and a `checkpoint`
   * is acknowledged only after everything before it is stored. Nothing that
   * waits on the network runs in it: read receipts go out behind it
   * (see ReadStateService), so a slow call never holds later events. Ephemeral events
   * (`status`, `typing`, `catchingUp`, `contactUpdated`, ...) skip it.
   */
  private queue: Promise<void> = Promise.resolve();
  /** The connect attempt in flight, if any; callers join it rather than starting a second. */
  private startPromise: Promise<void> | null = null;
  /**
   * True from the first successful connect until `stop()`. From then on a
   * `start()` while the connection is down reconnects the backend (the Retry
   * buttons and the retry timer) instead of repeating the initial sync.
   */
  private connected = false;
  /**
   * The `after-ready` post-connect steps, running in the background: a
   * connect is done once the session is ready, so Retry and startup never
   * wait on a plugin's start, and `stop()` never waits long for one.
   */
  private postReady: Promise<void> | null = null;
  /** Bumped on stop; queued handlers from older generations are dropped. */
  private generation = 0;
  /**
   * While true (until an initial sync succeeds), queued events are parked in
   * `backlog` instead of running. The backlog survives a failed start and is
   * replayed after the next successful one: signal-cli won't redeliver them.
   */
  private gated = true;
  private backlog: { event: string; task: () => Promise<void> | void }[] = [];
  private pruneTimer: Cancel | null = null;
  /**
   * "Catching up" (see `startCatchUp`): one tracker drives both the sidebar's
   * freeze (`session.catchingUp`) and the hold on notifications
   * (`session.notificationsHeld`), so the two can never end at different times.
   */
  private readonly catchUp: CatchUpTracker;
  /**
   * Bumped by every `startCatchUp`. A `caughtUp` is stamped with it when it
   * arrives, because it is queued behind the messages before it and runs
   * later; if a newer catch-up started in between, it belongs to the old one
   * and must not end the new one.
   */
  private catchUpEpoch = 0;
  /** The newest catch-up number the backend has announced (see `CatchUpMark`). */
  private backendCatchUpSeq = 0;
  /** A pending steady-state retry after `account-unavailable` (see `doStart`'s catch). */
  private accountRetryCancel: Cancel | null = null;
  /** The pending automatic try after a failed connection, and how many it has made since a success. */
  private reconnectCancel: Cancel | null = null;
  private reconnectAttempts = 0;
  constructor(private readonly deps: SyncServiceDeps) {
    this.receipts = deps.receipts ?? new ReceiptBuffer();
    this.pendingOps = deps.pendingOps ?? new PendingOpsBuffer();
    this.reactionWatch = deps.reactionWatch ?? new ReactionWatch();
    this.onError = deps.onError ?? consoleReporter;
    this.expiry =
      deps.expiry ??
      new ExpiryService({
        backend: deps.backend,
        repository: deps.repository,
        stores: deps.stores,
        clock: deps.clock,
        scheduler: deps.scheduler,
        ...(deps.deleted ? { deleted: deps.deleted } : {}),
        ...(deps.releaseAttachments ? { releaseAttachments: deps.releaseAttachments } : {}),
        ...(deps.purgeIntervalMs !== undefined ? { purgeIntervalMs: deps.purgeIntervalMs } : {}),
        onError: this.onError,
      });
    this.expiry.attach({
      isConnected: () => this.connected,
      generation: () => this.generation,
      runQueued: (name, task) => {
        this.queue = this.queue.then(() => this.run(name, task));
      },
      announceRemoved: (message) => {
        this.announceRemoved(message);
      },
    });
    this.directory =
      deps.directory ??
      new ConversationDirectory({
        backend: deps.backend,
        repository: deps.repository,
        stores: deps.stores,
        clock: deps.clock,
        onError: this.onError,
      });
    this.directory.attach({ generation: () => this.generation });
    this.readState =
      deps.readState ??
      new ReadStateService({
        backend: deps.backend,
        repository: deps.repository,
        stores: deps.stores,
        clock: deps.clock,
        scheduler: deps.scheduler,
        schedulePurge: (delayMs) => {
          this.expiry.schedulePurge(delayMs);
        },
      });
    this.phonePrivacy =
      deps.phonePrivacy ??
      new PhonePrivacyService({
        backend: deps.backend,
        stores: deps.stores,
        scheduler: deps.scheduler,
        readState: this.readState,
        onError: this.onError,
      });
    this.profile =
      deps.profile ??
      new ProfileService({ backend: deps.backend, stores: deps.stores, onError: this.onError });
    this.deleteSync = new DeleteSyncService({
      repository: deps.repository,
      stores: deps.stores,
      announceRemoved: (message) => {
        this.announceRemoved(message);
      },
      rememberPurged: (id) => {
        this.expiry.rememberPurged(id);
      },
      ...(deps.deleted ? { deleted: deps.deleted } : {}),
      ...(deps.releaseAttachments ? { releaseAttachments: deps.releaseAttachments } : {}),
      onError: this.onError,
    });
    this.catchUp = new CatchUpTracker({
      clock: deps.clock,
      scheduler: deps.scheduler,
      isBusy: () => this.hasPendingEvents(),
      onChange: (catchingUp) => {
        const session = this.deps.stores.session.getState();
        session.setCatchingUp(catchingUp);
        session.setNotificationsHeld(catchingUp);
      },
      // Counts and reasons only, so a report of previews cycling or
      // notifications arriving on wake can be told apart from the log: which
      // kind of run, how it ended.
      onStart: ({ strict, restarted }) => {
        log.info('catch-up started', { strict, restarted });
      },
      onEnd: (reason, { strict, messages }) => {
        const detail = { reason, strict, messages };
        if (
          reason === 'ceiling' &&
          this.deps.backend.capabilities.features.has('catchingUpSignal')
        ) {
          // This backend promises a `caughtUp`; hitting the ceiling means it never came.
          log.warn('catch-up ended by its ceiling before caughtUp', detail);
        } else {
          log.info('catch-up ended', detail);
        }
      },
    });
  }

  /**
   * Connects (or reconnects) and, the first time, performs the initial sync.
   * Safe to call repeatedly: a call while a connect is in flight joins it, one
   * while the connection is healthy does nothing, and one after a dropped or
   * failed connection (the Retry buttons, the retry timer) reconnects.
   */
  start(): Promise<void> {
    if (this.startPromise) return this.startPromise;
    if (this.connected) {
      const { link } = this.deps.stores.session.getState();
      if (link !== 'error' && link !== 'offline') return Promise.resolve();
    }
    // A try made by hand (Retry, start-up) starts the waits over; the timer's own try keeps counting.
    if (!this.autoStarting) this.resetReconnect();
    const attempt: Promise<void> = (this.connected ? this.doReconnect() : this.doStart()).finally(
      () => {
        if (this.startPromise === attempt) this.startPromise = null;
      },
    );
    this.startPromise = attempt;
    return attempt;
  }

  /** True while the reconnect timer's own `start()` is being made (it must not reset the waits). */
  private autoStarting = false;

  /** Forgets the pending automatic try and the waits so far. */
  private resetReconnect(): void {
    this.reconnectCancel?.();
    this.reconnectCancel = null;
    this.reconnectAttempts = 0;
    this.deps.stores.session.getState().setRetrying(false);
  }

  /** Plans the next automatic try after a connection failure, unless one is planned. */
  private scheduleReconnect(): void {
    if (this.reconnectCancel) return;
    const base = Math.min(RECONNECT_FIRST_MS * 2 ** this.reconnectAttempts, RECONNECT_MAX_MS);
    const random = this.deps.random ?? Math.random;
    const delay = Math.round(base * (1 - RECONNECT_JITTER * random()));
    this.reconnectAttempts++;
    this.deps.stores.session.getState().setRetrying(true);
    log.info('reconnecting later', { attempt: this.reconnectAttempts, delayMs: delay });
    this.reconnectCancel = this.deps.scheduler.setTimeout(() => {
      this.reconnectCancel = null;
      this.deps.stores.session.getState().setRetrying(false);
      this.autoStarting = true;
      const attempt = this.start();
      this.autoStarting = false;
      attempt.catch(
        ignored('an automatic try’s failure is already reported by the connect itself'),
      );
    }, delay);
  }

  private async doStart(): Promise<void> {
    const { backend, stores } = this.deps;
    // A fresh attempt (manual or the steady-state retry below) supersedes
    // any retry still pending from an earlier failure.
    this.accountRetryCancel?.();
    this.accountRetryCancel = null;
    stores.session.getState().setBackendKind(backend.kind);
    stores.session.getState().markConnecting();
    this.gated = true;
    this.subscribe();
    // "Catching up" from here; `subscribe()` wired the events that end it.
    this.startCatchUp();
    // Until the connected daemon has been asked, nothing that depends on the
    // phone's privacy settings (read receipts, typing, link previews) may go
    // out. `PhonePrivacyService.refresh` settles this right after `connect()`.
    stores.session.getState().setPhonePrivacy({ status: 'pending', values: UNKNOWN_PHONE_PRIVACY });
    try {
      await backend.connect();
      this.restartCatchUpForConnectedBackend();
      await this.phonePrivacy.refresh();
      await this.initialSync();
    } catch (error) {
      // Drop the subscriptions so a retry doesn't double-subscribe, but keep the
      // backlog: those envelopes are gone from the daemon once delivered.
      this.unsubscribeAll();
      this.disposeCatchUp();
      this.failConnect(error, 'initial sync failed');
      if (toAppError(error).kind === 'account-refused') await this.showSaved();
      throw error;
    }
    this.connected = true;
    this.resetReconnect();
    // Before the gate opens: nothing live can have been let through yet, so
    // whatever listens for it (notifications) is ready for the first one.
    await this.deps.postConnect?.run('before-live');
    stores.session.getState().markSynced();
    this.openGate();
    this.armCatchUpQuiet();
    this.expiry.schedulePurge(0);
    this.runPostReady();
  }

  /**
   * Reconnects after the connection dropped or the last attempt failed, once
   * the initial sync has already succeeded: the subscriptions and the gate
   * stay as they are. When the backend's stream gave up (`error`) it starts
   * over, so this does what its offline-to-online step would: catch up again
   * and read the phone's settings again. When the stream is only waiting to
   * retry (`offline`), `connect()` makes it retry now, and the backend's
   * status events do the rest.
   */
  private async doReconnect(): Promise<void> {
    const { backend, stores } = this.deps;
    const startedOver = stores.session.getState().link === 'error';
    this.accountRetryCancel?.();
    this.accountRetryCancel = null;
    if (startedOver) this.startCatchUp();
    try {
      await backend.connect();
      if (startedOver) {
        this.restartCatchUpForConnectedBackend();
        await this.phonePrivacy.refresh();
        this.armCatchUpQuiet();
        // The stream's own `open` may still be on its way; don't leave the
        // banner on the old error until it arrives.
        stores.session.getState().setLink(backend.getStatus());
      }
    } catch (error) {
      if (startedOver) this.disposeCatchUp();
      this.failConnect(error, 'reconnect failed');
      throw error;
    }
    this.resetReconnect();
    await this.deps.postConnect?.run('before-live');
    this.runPostReady();
  }

  /** Starts the `after-ready` steps in the background, unless a run is already going. */
  private runPostReady(): void {
    const { postConnect } = this.deps;
    if (!postConnect || this.postReady) return;
    const run: Promise<void> = postConnect
      .run('after-ready')
      .catch((error: unknown) => {
        this.onError(error, 'post-connect steps failed');
      })
      .finally(() => {
        if (this.postReady === run) this.postReady = null;
      });
    this.postReady = run;
  }

  /** Resolves once the post-connect steps that follow a connect have finished (tests, startup). */
  settled(): Promise<void> {
    return this.postReady ?? Promise.resolve();
  }

  /** Records a failed connect in the session store and logs it, once. */
  private failConnect(error: unknown, context: string): void {
    const { stores } = this.deps;
    const appError = toAppError(error);
    stores.session.getState().markFailed(appError);
    // The single place this failure is logged (see `wasConnectionErrorReported`):
    // an expected setup state (no account yet, signal-cli not installed, …)
    // is routed to its own screen and logged once at info, not at error;
    // a real failure still logs once, at error, never from the other
    // places (App.tsx, ConnectionBanner) that also observe this rejection.
    const setupMessage = SETUP_STATE_MESSAGES[appError.kind];
    if (setupMessage !== undefined) log.info(setupMessage);
    else this.onError(error, context);
    markConnectionErrorReported(error);
    // The backend already backed off restarting signal-cli a few times
    // (see SignalCliBackend's `resolveAccount`); keep that going at a
    // slower, steady pace rather than leaving it to a manual Retry click —
    // this must never happen for `no-account`/`account-required`, which
    // mean the user has to act (link, or enter an account number).
    // What needs the user is left to them (the backend's own `error` status may have planned a try).
    if (RECONNECT_KINDS.has(appError.kind)) this.scheduleReconnect();
    else this.resetReconnect();
    if (appError.kind === 'account-unavailable') {
      this.accountRetryCancel = this.deps.scheduler.setTimeout(() => {
        this.accountRetryCancel = null;
        this.start().catch(
          ignored('an automatic retry’s failure is already reported by the connect itself'),
        );
      }, ACCOUNT_UNAVAILABLE_RETRY_MS);
    }
  }

  /**
   * Begins "catching up": the sidebar freeze, and the hold on notifications.
   * One rule for both, so they always end together: on `caughtUp`, the quiet
   * period, or the ceiling. The ceiling is long when the backend is known to
   * send `caughtUp` (the `catchingUpSignal` feature), because then it is only a
   * safety net and a backlog still draining when it fires would cycle through
   * the sidebar's previews and all notify; without that signal it is the short
   * one, so the UI never looks stuck on a backend that never says it's done.
   *
   * `ordered` is for a run started by the backend's own `catchingUp` when the
   * backend orders it before every message of the connection
   * (the `orderedCatchingUp` feature). The quiet period only ever covered a
   * `catchingUp` that could arrive late, and silence right after a wake is not
   * an end (network and server coming back, timers running late), so that
   * run ends on `caughtUp` or the ceiling alone.
   */
  private startCatchUp(ordered = false): void {
    this.catchUpEpoch += 1;
    this.catchUp.start(
      this.deps.backend.capabilities.features.has('catchingUpSignal')
        ? SIGNALLED_CATCH_UP_CEILING_MS
        : undefined,
      { strict: ordered },
    );
  }

  /**
   * The catch-up begun at the top of `doStart` was sized before the backend had
   * been asked for its version, so a build that sends `caughtUp` was treated
   * as one that doesn't: the short ceiling and a quiet period instead of the
   * long ceiling and `caughtUp` alone. Its own `catchingUp` can't fix that, as
   * events are ignored during the initial sync. Once connected, begin it
   * again the way `catchingUp` would have. Nothing is released early: the new
   * run only ever lasts longer, and a `caughtUp` already parked is still
   * applied when the gate opens (the epoch is unchanged).
   */
  private restartCatchUpForConnectedBackend(): void {
    const { backend } = this.deps;
    if (!backend.capabilities.features.has('catchingUpSignal')) return;
    this.catchUp.start(SIGNALLED_CATCH_UP_CEILING_MS, {
      strict: backend.capabilities.features.has('orderedCatchingUp'),
    });
  }

  private armCatchUpQuiet(): void {
    this.catchUp.armQuiet();
  }

  private disposeCatchUp(): void {
    this.catchUp.dispose();
    // The tracker stops without notifying, so the flags it last set would
    // otherwise stay on (a sidebar stuck on "Loading…" after a failed start).
    const session = this.deps.stores.session.getState();
    session.setCatchingUp(false);
    session.setNotificationsHeld(false);
  }

  /** Releases events parked during initial sync, in arrival order. */
  private openGate(): void {
    this.gated = false;
    const parked = this.backlog;
    this.backlog = [];
    for (const { event, task } of parked) this.enqueue(event, task);
  }

  private enqueue(event: string, task: () => Promise<void> | void): void {
    const generation = this.generation;
    this.queued++;
    this.queue = this.queue.then(() => {
      if (generation === this.generation) return this.run(event, task, true);
      this.queued--;
      return undefined;
    });
  }

  /** Tasks waiting in (or running in) this queue. */
  private queued = 0;

  /** Whether events are still waiting in this queue or in the backend's own. */
  private hasPendingEvents(): boolean {
    return this.queued > 0 || this.deps.backend.hasPendingEvents();
  }

  private unsubscribeAll(): void {
    for (const off of this.unsubscribers) off();
    this.unsubscribers = [];
  }

  async stop(): Promise<void> {
    if (this.startPromise)
      await this.startPromise.catch(
        ignored('stop only waits for the start to settle; its failure went to its caller'),
      );
    this.accountRetryCancel?.();
    this.accountRetryCancel = null;
    this.resetReconnect();
    this.phonePrivacy.cancelRetry();
    this.pruneTimer?.();
    this.expiry.teardown();
    this.pruneTimer = null;
    this.disposeCatchUp();
    // Steps due again after a reconnect; one still running stops after its
    // current step, and a step that hangs is only waited for briefly.
    this.deps.postConnect?.reset();
    await this.waitForPostReady();
    await this.idle();
    // A read receipt still in flight goes out before the connection is closed,
    // but a hung one is only waited for briefly.
    await this.readState.waitForReceipts();
    // Disconnect while still subscribed so the final "offline" status reaches the store.
    await this.deps.backend.disconnect();
    this.teardown();
    this.startPromise = null;
    this.connected = false;
    this.deps.stores.session.getState().markStopped();
  }

  private async waitForPostReady(): Promise<void> {
    const running = this.postReady;
    if (!running) return;
    let cancel: Cancel | undefined;
    const gaveUp = new Promise<void>((resolve) => {
      cancel = this.deps.scheduler.setTimeout(resolve, POST_READY_STOP_WAIT_MS);
    });
    await Promise.race([running, gaveUp]);
    cancel?.();
    this.postReady = null;
  }

  private teardown(): void {
    this.generation++;
    this.unsubscribeAll();
    this.queue = Promise.resolve();
    this.readState.teardown();
    this.backlog = [];
    this.gated = true;
    this.parkedReactions = [];
    this.parkedPollOps = [];
    this.phonePrivacy.teardown();
  }

  /** Post-processing hooks (plugins, notifications) that should see stored state. */
  on<E extends keyof SyncEvents>(event: E, fn: (payload: SyncEvents[E]) => void): Unsubscribe {
    return this.events.on(event, fn);
  }

  /** Resolves once every queued event has been processed (tests, shutdown). */
  idle(): Promise<void> {
    return this.queue;
  }

  private selfId(): string | undefined {
    return this.deps.stores.session.getState().self?.id;
  }

  // ─── Initial sync ──────────────────────────────────────────────────────

  /**
   * Stores a contact, and the user's own profile when it is theirs. The initial
   * sync answers from what it has after a bounded wait on the contact listing,
   * so the real profile can arrive after `getSelf` gave a placeholder; a photo
   * set this session is kept.
   */
  private applyContact(contact: Contact): void {
    const { stores } = this.deps;
    const previous = stores.contacts.getState().byId[contact.id];
    stores.contacts.getState().upsert(contact);
    // A name or number that changed from one we held is a line in their chats; it
    // goes through the event queue (or waits behind the initial sync) like a message.
    for (const line of contactChangeLines(
      previous,
      contact,
      stores.conversations.getState().byId,
      this.selfId(),
      this.deps.clock.now(),
    )) {
      const task = (): Promise<void> => this.onMessage(line, false);
      if (this.gated) this.backlog.push({ event: 'contactLine', task });
      else this.enqueue('contactLine', task);
    }
    const self = stores.session.getState().self;
    if (self && contact.id === self.id) {
      // A photo set this session stands in for one the listing doesn't carry, but only while
      // the profile still has the photo it had: a photo that came with this update, or a
      // changed or removed one (`hasAvatar` / `avatarVersion` moved), replaces it.
      const avatarUrl = self.avatarUrl;
      const sameAvatar =
        contact.hasAvatar === self.hasAvatar && contact.avatarVersion === self.avatarVersion;
      const keep = avatarUrl && !contact.avatarUrl && sameAvatar;
      stores.session
        .getState()
        .setSelf({ ...contact, isSelf: true, ...(keep ? { avatarUrl } : {}) });
    }
  }

  /** Contacts announced while the initial sync was loading (see `contactsSeenDuringSync`). */
  private contactsSeenDuringSync: Map<string, Contact> | null = null;

  /**
   * The history import changed a chat that already had messages: `placed` went among or after the
   * stored ones. Their read state, the chat's preview and its unread count follow.
   */
  async historyPlaced(conversationId: ConversationId, placed: readonly Message[]): Promise<void> {
    const { repository, stores } = this.deps;
    await this.readState.settlePlaced(conversationId, placed);
    const latest = await latestPreviewMessage(repository, conversationId);
    if (latest) stores.conversations.getState().noteLatest(latest);
  }

  /**
   * The account is refused at startup, so nothing can be listed: the chats saved from an earlier run are
   * shown with their stored history. A failure here only leaves the app as empty as it would have been.
   */
  private async showSaved(): Promise<void> {
    const { repository, stores, snapshot } = this.deps;
    try {
      if (!snapshot?.restore()) return;
      const cursors = await repository.getReadCursors();
      stores.conversations.getState().setReadCursors(Object.fromEntries(cursors));
      for (const id of Object.keys(stores.conversations.getState().byId) as ConversationId[]) {
        const latest = await latestPreviewMessage(repository, id);
        if (latest) stores.conversations.getState().noteLatest(latest);
        await this.readState.recomputeUnread(id);
      }
      stores.session.getState().markOffline();
    } catch (error) {
      this.onError(error, 'showing the saved chats failed');
    }
  }

  private async initialSync(): Promise<void> {
    this.contactsSeenDuringSync = new Map();
    try {
      await this.runInitialSync();
    } finally {
      this.contactsSeenDuringSync = null;
    }
  }

  private async runInitialSync(): Promise<void> {
    const { backend, repository, stores } = this.deps;
    const [self, contacts, listedByBackend] = await Promise.all([
      backend.getSelf(),
      backend.listContacts(),
      backend.listConversations(),
    ]);
    const conversations = this.directory.admit(listedByBackend);
    stores.session.getState().setSelf(self);
    stores.contacts.getState().upsertMany([self, ...contacts]);
    // Anything announced while those answers were being built is newer.
    for (const contact of this.contactsSeenDuringSync?.values() ?? []) this.applyContact(contact);
    this.directory.grandfatherRequests(conversations, await repository.getReadCursors());
    stores.conversations.getState().upsertMany(conversations);
    this.seedHistoryLocalState(conversations);

    await this.expiry.recoverHistoryTimers();
    const cursors = await repository.getReadCursors();
    const seeded = await Promise.all(
      conversations.map(async (conv) => {
        const result = await this.seedConversation(conv, cursors.get(conv.id));
        cursors.set(conv.id, result.cursor);
        return { conv, hasRealMessage: result.hasRealMessage };
      }),
    );
    // Stale peers (see ConversationDirectory.settleSeeded).
    const stale = this.directory.settleSeeded(seeded);
    for (const id of stale) cursors.delete(id);
    const listed = conversations.filter((c) => !stale.includes(c.id));
    while ((await this.purgeExpired()) === 500) {
      // Drain expired cache entries before setting ready or exposing message previews.
    }
    stores.conversations.getState().setReadCursors(Object.fromEntries(cursors));
    await Promise.all(listed.map((c) => this.readState.recomputeUnread(c.id)));
    this.directory.checkHistoryOutgoing();
  }

  /**
   * One-time seed only: a conversation's `historyArchived` hint
   * (`Conversation.historyArchived`, see core/domain/types.ts) sets
   * localStore's own `archived` flag, but only for a conversation that has
   * no local state at all yet. A conversation the user has already touched
   * in Snowdrop — even to explicitly un-archive it — keeps its own state
   * forever; this never looks at it again past the first time it appears.
   */
  private seedHistoryLocalState(conversations: readonly Conversation[]): void {
    const local = this.deps.stores.local.getState();
    for (const conv of conversations) {
      if (conv.historyArchived && !local.conversations[conv.id]) local.setArchived(conv.id, true);
    }
  }

  /**
   * Makes sure a conversation has local history and a read cursor (a seq),
   * and reports whether it has a real (non-system) message anywhere in
   * local storage now that this has run — used to drop a stale peer-only
   * direct conversation (see `initialSync`).
   */
  private async seedConversation(
    conv: Conversation,
    storedCursor: number | undefined,
  ): Promise<{ cursor: number; hasRealMessage: boolean }> {
    const { backend, repository, stores } = this.deps;
    let cursor = storedCursor;
    if (
      backend.capabilities.features.has('history') &&
      !isDeletedRequest(stores, conv.id) &&
      (await repository.count(conv.id)) === 0
    ) {
      // Imported history only enriches a chat: when it can't be read, the chat
      // starts without it instead of failing the whole initial sync.
      const page = await backend
        .fetchHistory(conv.id, { limit: this.deps.seedPageSize ?? 50 })
        .catch((error: unknown) => {
          log.warn('history unavailable for a chat', { reason: toAppError(error).kind });
          const none: { messages: Message[]; hasMoreBefore: boolean; readUpTo?: number } = {
            messages: [],
            hasMoreBefore: false,
          };
          return none;
        });
      // Checked again after the (slow) fetch: the user may have deleted it meanwhile.
      const stored = isDeletedRequest(stores, conv.id)
        ? []
        : await repository.upsertMany(this.deps.deleted?.keep(page.messages) ?? page.messages, {
            backfill: false,
            merge: mergeDuplicate,
          });
      acceptForOutgoing(stores, stored);
      if (cursor === undefined && page.readUpTo !== undefined) {
        const readUpTo = page.readUpTo;
        // Convert the backend's timestamp-based position into our seq space.
        const read = stored.filter((m) => m.sentAt <= readUpTo);
        cursor = read.at(-1)?.seq ?? (stored[0]?.seq ?? 1) - 1;
      }
    }
    // The sidebar preview shows the absolute newest stored message, system
    // lines included (that's the existing, intentional behaviour); ordering
    // (`bumpActivity`) must never move for one, so it's computed separately
    // — reusing `latest` without another lookup in the common case where
    // it's already real.
    const latest = await latestPreviewMessage(repository, conv.id);
    if (latest) stores.conversations.getState().noteLatest(latest);
    const latestReal =
      latest?.kind === 'normal' ? latest : await latestRealMessage(repository, conv.id);
    if (latestReal) stores.conversations.getState().bumpActivity(conv.id, latestReal.sentAt);
    // First sight with no read info: everything stored *before this session* is
    // read. Live events are gated until after this, so they still count.
    cursor ??= latest?.seq ?? 0;
    if (cursor !== storedCursor) await repository.setReadCursor(conv.id, cursor);
    return { cursor, hasRealMessage: latestReal !== undefined };
  }

  // ─── Read state ────────────────────────────────────────────────────────

  /** Starts pending imported timers for messages the UI reports as visible (see {@link ExpiryService}). */
  readHistoryMessages(conversationId: ConversationId, ids: readonly MessageId[]): Promise<void> {
    return this.expiry.readHistoryMessages(conversationId, ids);
  }

  /** Purges at `at` (epoch ms) a message whose timer was set outside this service (one just sent). */
  noteExpiry(at: number): void {
    this.expiry.noteExpiry(at);
  }

  /** Deletes disappearing messages whose time is up, locally and in the UI. */
  purgeExpired(): Promise<number> {
    return this.expiry.purgeExpired();
  }

  /**
   * Marks everything in a conversation as read (see {@link ReadStateService}).
   * Kept here for the UI and plugin host, which reach it through the sync service.
   */
  markConversationRead(conversationId: ConversationId): Promise<void> {
    return this.readState.markConversationRead(conversationId);
  }

  /** Read receipts for a conversation just accepted (see {@link ReadStateService}). */
  sendHeldReadReceipts(conversationId: ConversationId): Promise<void> {
    return this.readState.sendHeldReadReceipts(conversationId);
  }

  // ─── Phone privacy settings and profile ───────────────────────────────

  /** Settings → Privacy (see {@link PhonePrivacyService.update}). */
  updatePhonePrivacy(patch: PhonePrivacyPatch): Promise<boolean> {
    return this.phonePrivacy.update(patch);
  }

  /** Settings → Profile (see {@link ProfileService.update}). */
  updateProfile(update: ProfileUpdate): Promise<string | null> {
    return this.profile.update(update);
  }

  private isViewing(conversationId: ConversationId): boolean {
    const ui = this.deps.stores.ui.getState();
    // A chat the user marked unread by hand holds until they interact with it: what arrives meanwhile
    // is not read for them (S8).
    if (this.deps.stores.local.getState().conversations[conversationId]?.markedUnread === true)
      return false;
    // Only when the newest messages are actually on screen (the list reports scrolling away).
    return uiSelectors.viewing(conversationId)(ui);
  }

  // ─── Events ────────────────────────────────────────────────────────────

  private subscribe(): void {
    const { backend } = this.deps;
    const on = <E extends keyof BackendEvents>(
      event: E,
      /** `live` is false when the event was parked behind the initial sync. */
      handler: (payload: BackendEvents[E], live: boolean) => Promise<void> | void,
      immediate = false,
    ): void => {
      this.unsubscribers.push(
        backend.on(event, (payload) => {
          if (immediate) {
            void this.run(event, () => handler(payload, true));
            return;
          }
          if (this.gated) this.backlog.push({ event, task: () => handler(payload, false) });
          else this.enqueue(event, () => handler(payload, true));
        }),
      );
    };

    on(
      'accountRefused',
      () => {
        const error = new AppError(
          'account-refused',
          'Signal no longer accepts this computer. It may have been removed from your linked devices.',
        );
        this.deps.stores.session.getState().markFailed(error);
        this.resetReconnect();
        // Nothing more can come of this connection; what is stored and shown stays.
        void this.deps.backend
          .disconnect()
          .catch(ignored('the account is refused: there is nothing left to close cleanly'));
      },
      true,
    );

    // Status and typing are ephemeral: applied immediately, not queued.
    on(
      'status',
      (status) => {
        // Coming back online from any other state (the stream's first retries report
        // `connecting`, a failed reconnect `error`) means signal-cli may have queued
        // messages again. Not the very first connect (`connected` is still false): the
        // `doStart` call above already covers it. Not a Retry that is reconnecting from
        // an error either: `doReconnect` started that run itself.
        const { link } = this.deps.stores.session.getState();
        const retrying = link === 'error' && this.startPromise !== null;
        if (status === 'online' && this.connected && link !== 'online' && !retrying) {
          // Our own stream dropped, which says nothing about whether signal-cli
          // reconnected too. If its `catchingUp` already started a strict run,
          // keep it: restarting would bring back a quiet period that could end
          // it before the backlog. If it comes after, it restarts the run strictly.
          if (!this.catchUp.isStrict) {
            this.startCatchUp();
            this.armCatchUpQuiet();
          }
          // The daemon may have restarted: read the phone's settings again.
          void this.phonePrivacy.refresh();
        }
        // Reads made while the connection was down were never reported: report them now.
        if (status === 'online' && this.connected) this.readState.resendFailedReads();
        if (status === 'online') this.resetReconnect();
        // The event stream gave up and no failure came with it (a failed connect stores its own):
        // say what happened, and try again on our own.
        if (status === 'error' && this.connected) {
          if (!this.deps.stores.session.getState().error)
            this.deps.stores.session
              .getState()
              .markFailed(new AppError('connection-lost', 'The event stream gave up'));
          if (RECONNECT_KINDS.has(this.deps.stores.session.getState().error?.kind ?? 'unknown'))
            this.scheduleReconnect();
        }
        this.deps.stores.session.getState().setLink(status);
      },
      true,
    );
    // The phone's privacy settings changed (patches/signal-cli 0018). Ephemeral:
    // applied at once, never parked behind the initial sync.
    on(
      'phonePrivacyChanged',
      () => {
        void this.phonePrivacy.refresh();
      },
      true,
    );
    // Held read receipts leave (or are dropped) the moment the settings are known.
    this.unsubscribers.push(this.phonePrivacy.watch());
    // signal-cli reconnected to the server by itself (after a sleep or a network
    // change; our own stream never dropped) and is draining what queued up
    // (patches/signal-cli 0020, build 21+): catch up again, like after an offline period.
    // Applied at once, not queued: behind a message backlog it would come too
    // late to cover those messages. During the initial sync the tracker is
    // already catching up and the quiet period must not start yet, so it is
    // ignored there.
    on(
      'catchingUp',
      (mark) => {
        if (mark) this.backendCatchUpSeq = mark.seq;
        if (this.gated) return;
        this.startCatchUp(backend.capabilities.features.has('orderedCatchingUp'));
        this.armCatchUpQuiet();
      },
      true,
    );
    // Queued (and parked behind the initial sync) like messages, so catch-up
    // ends only once every message before it has reached the stores. It is
    // stamped on arrival (see `catchUpEpoch`): one that was already waiting
    // when a newer catch-up began belongs to the one before.
    this.unsubscribers.push(
      backend.on('caughtUp', (mark) => {
        const epoch = this.catchUpEpoch;
        // Numbered by the backend when the signal arrived there: the backend
        // emits it behind its own queue, so a newer catch-up may have begun
        // by now even though the epoch above is current.
        const stale = mark !== undefined && mark.seq < this.backendCatchUpSeq;
        const end = (): void => {
          if (stale || epoch !== this.catchUpEpoch) {
            log.info('ignored a caughtUp that belongs to an earlier catch-up');
            return;
          }
          this.catchUp.finish();
        };
        if (this.gated) this.backlog.push({ event: 'caughtUp', task: end });
        else this.enqueue('caughtUp', end);
      }),
    );
    on(
      'typing',
      (e) => {
        this.deps.stores.typing
          .getState()
          .setTyping(e.conversationId, e.authorId, e.typing, this.deps.clock.now());
        this.schedulePrune();
      },
      true,
    );
    on(
      'contactUpdated',
      (contact) => {
        // During the initial sync the answers it is about to store may be
        // older than this: remember the newest per contact and re-apply after.
        this.contactsSeenDuringSync?.set(contact.id, contact);
        this.applyContact(contact);
      },
      true,
    );
    // Ephemeral, like status/typing: a stale answer waiting behind the
    // initial sync backlog would show "Getting it from your phone…" long
    // after it was actually resolved.
    on(
      'attachmentBackfill',
      (e) => {
        this.deps.stores.session
          .getState()
          .setAttachmentBackfill(`${e.targetAuthorId}\u0000${e.targetSentAt}`, {
            status: e.status,
            attachmentIds: e.attachmentIds,
          });
      },
      true,
    );
    on('conversationUpdated', (conv) => {
      this.directory.upsertConversation(conv);
    });
    on('message', (m, live) => this.onMessage(m, live));
    on('messageEdited', (e) =>
      this.updateMessage(e.conversationId, messageId(e.authorId, e.targetSentAt), (m) =>
        // Like Desktop, an edit that reaches the server more than two days after the
        // message is dropped (the user's own note-to-self is exempt).
        e.serverAt !== undefined && isTooOldToEdit(m, e.serverAt, this.selfId() ?? null)
          ? m
          : applyEdit(m, {
              body: e.body,
              ranges: e.ranges,
              editedAt: e.editedAt,
              ...(e.previews ? { previews: e.previews } : {}),
            }),
      ),
    );
    on('messageDeleted', (e) =>
      this.removeContent(e.conversationId, messageId(e.authorId, e.targetSentAt), e.deletedBy),
    );
    on('messagePinned', (e, live) => this.onPinned(e, live));
    on('reaction', (e, live) => this.onReaction(e, live));
    on('pollVote', (e, live) => this.onPollVote(e, live));
    on('pollTerminate', (e, live) => this.onPollTerminate(e, live));
    on('receipt', (e) => this.onReceipt(e));
    on('readSync', (e) => this.readState.applyReadSync(e));
    // Applied in the queue, behind the messages it may name; nothing is sent back.
    on('deleteForMe', (e) => this.deleteSync.apply(e));
    // Quiet state changes (no notification, nothing sent), so they neither hold nor
    // wait for the notification machinery: only the queue, so the chats they name exist.
    on('messageRequestResponse', (e) => this.deps.onRequestAnswered?.(e));
    on('identityVerified', (e) => this.deps.onVerificationSynced?.(e));
    // Queued like everything else (and parked behind the initial-sync gate),
    // so the transport only learns a position once everything before it has
    // been written to the repository. A lost ack just means re-delivery.
    on('checkpoint', (e) => {
      this.deps.backend.acknowledge(e.cursor);
    });
  }

  private async run(
    event: string,
    fn: () => Promise<void> | void,
    /** Came from the queue: counts down `queued` when done. */
    queued = false,
  ): Promise<void> {
    try {
      await fn();
    } catch (error) {
      // One bad event must not stall the queue.
      this.onError(error, `sync: ${event} handler failed`);
    } finally {
      if (queued) this.queued--;
    }
  }

  private async onMessage(incoming: Message, live: boolean): Promise<void> {
    // A message processed (not merely arrived) means the backlog is still
    // flowing: the quiet period is measured on the same step that decides
    // whether it notifies (`messageArrived` is emitted at the end of this
    // method), so it cannot end while stored-but-unprocessed messages are
    // still queued behind it.
    try {
      const { repository, stores } = this.deps;
      // A re-delivered (replayed) disappearing message must not come back
      // after it has been purged, nor flash in if it is already due.
      if (this.expiry.hasPurged(incoming.id)) return;
      // The same after a restart: what the user deleted for themselves (or that expired) is
      // remembered by id, and a replay must not bring it back. A chat's cleared mark is a sent
      // time on another sender's clock, so it is only compared with the time the server
      // received this message (never with its sent time); with no server time, ids only.
      if (this.deps.deleted?.isTombstoned(incoming.id)) return;
      const receivedByServer = serverReceivedAt(incoming);
      const clearedUpTo = this.deps.deleted?.clearedUpTo(incoming.conversationId);
      if (
        receivedByServer !== undefined &&
        clearedUpTo !== undefined &&
        receivedByServer <= clearedUpTo
      )
        return;
      if (incoming.expiresAt !== undefined && incoming.expiresAt <= this.deps.clock.now()) {
        this.expiry.rememberPurged(incoming.id);
        return;
      }
      // A delete/reaction/edit/pin that beat this message (out of order, or a
      // race with our own send) is replayed before the message is ever stored
      // or emitted, so it never has a window to show up "undone".
      // Someone the user deleted wrote again: it is a fresh message request.
      // Only a real message does: a system line (a decrypt failure, a changed
      // safety number, a timer change) from them never brings the chat back.
      if (incoming.authorId !== this.selfId() && incoming.kind === 'normal')
        stores.local.getState().clearDeleted(incoming.conversationId);
      // A burst of held-back messages from someone whose key changed brings one
      // "Safety Number … has changed" line, not one each: skip it while the last
      // line in the chat is already that one.
      const changedKey =
        incoming.systemAction?.kind === 'safety-number'
          ? incoming.systemAction.contactId
          : undefined;
      // The key behind a verified badge changed, unless this is a replay of a line already stored.
      // Decided before the write, so a storage error after a real change still flips the badge
      // (and a replay after the user verified the key again does not).
      const newKeyChange =
        changedKey !== undefined && !(await repository.get(incoming.id)) ? changedKey : undefined;
      if (newKeyChange !== undefined)
        stores.identities.getState().setTrust(newKeyChange, 'untrusted');
      if (changedKey !== undefined && this.repeatsLastLine(incoming)) return;
      const queued = this.pendingOps.take(incoming.id, this.deps.clock.now());
      let toStore = queued.reduce((m, op) => op(m), incoming);
      // A delivery/read receipt that beat the phone's copy of its own message (a send made on the
      // phone) is claimed the way a Snowdrop send claims it.
      if (incoming.authorId === this.selfId()) {
        const late = this.receipts.take(incoming.sentAt, this.deps.clock.now());
        if (late) {
          const receipts = mergeReceipts(toStore.receipts, late.recipients);
          toStore = {
            ...toStore,
            status: advanceStatus(toStore.status, late.status),
            ...(receipts ? { receipts } : {}),
          };
        }
      }
      const { message, created } = await repository.upsert(toStore, mergeDuplicate);
      const id = message.conversationId;
      // Our own message, including one sent from the phone, accepts the chat.
      acceptForOutgoing(stores, [message]);
      stores.messages.getState().appendLive(message);
      // System lines (decrypt failures, timer changes) are stored and shown
      // like any other message, but must never move a chat up or (below)
      // create one on their own — only a real message does either.
      if (message.kind === 'normal') {
        stores.conversations.getState().bumpActivity(id, message.sentAt);
        this.directory.noteReal(id);
      }
      // Our own message echoed back while one of our sends in this chat is still unsettled: the
      // echo is stored under a fresh, later seq than the one the send reserved, so it would read as
      // newer than a reply that arrived meanwhile. The send notes it itself once it has settled.
      if (!(created && message.authorId === this.selfId() && hasPendingRow(stores, id)))
        stores.conversations.getState().noteLatest(message);
      stores.typing.getState().setTyping(id, message.authorId, false, this.deps.clock.now());
      if (message.kind === 'normal' && !stores.conversations.getState().byId[id])
        this.directory.ensureConversation(message);
      if (message.expiresAt !== undefined)
        this.expiry.schedulePurge(message.expiresAt - this.deps.clock.now());
      this.readState.noteArrival(message);
      // A re-delivery must not count twice or re-notify plugins.
      if (!created) return;
      // New activity brings an archived chat back to the list, like Signal Desktop
      // (it does so for a muted one too, unless "keep muted chats archived" is on).
      if (message.kind === 'normal') stores.local.getState().unarchive(id);
      // Only awaited when a read is parked for it: an extra await here would let the UI see the
      // message before its read state is settled.
      if (this.readState.hasParkedRead(message)) await this.readState.claimParkedRead(message);
      await this.updateReadState(message);
      this.events.emit('message', message);
      const serverAt = serverReceivedAt(incoming);
      this.events.emit('messageArrived', {
        message,
        live,
        ...(serverAt !== undefined ? { serverAt } : {}),
      });
      if (this.parkedReactions.length > 0 && message.authorId === this.selfId())
        await this.replayParkedReactions(message, live);
      if (this.parkedPollOps.length > 0 && message.poll)
        await this.replayParkedPollOps(message, live);
    } finally {
      this.catchUp.onMessage();
    }
  }

  /** Whether the newest loaded message is a system line with the same button for the same person. */
  private repeatsLastLine(line: Message): boolean {
    const window = this.deps.stores.messages.getState().windows[line.conversationId];
    const lastId = window?.anchoredToPresent ? window.ids[window.ids.length - 1] : undefined;
    const last = lastId === undefined ? undefined : window?.byId[lastId];
    return (
      last?.kind === 'system' &&
      last.systemAction?.kind === 'safety-number' &&
      line.systemAction?.kind === 'safety-number' &&
      last.systemAction.contactId === line.systemAction.contactId
    );
  }

  private async updateReadState(message: Message): Promise<void> {
    const { stores } = this.deps;
    const id = message.conversationId;
    const selfId = this.selfId();
    if (!selfId || message.seq === undefined) return;
    if (message.authorId === selfId) {
      // Sent from another of our devices: we've evidently read up to here.
      await this.readState.noteOwnMessage({
        conversationId: id,
        seq: message.seq,
        sentAt: message.sentAt,
      });
    } else if (this.isViewing(id)) {
      this.followReadMarker(id, message.seq);
      // The receipt is a network call: it runs behind the queue, never in it.
      await this.readState.markReadLocally(id);
    } else {
      stores.conversations.getState().applyIncoming(message, selfId);
    }
  }

  /**
   * A message read on arrival (the user was looking at the chat, N4) does not start a "New"
   * divider: while the divider's marker sits at the newest message and nothing is unread, it
   * follows such arrivals. A marker left behind by unread messages (opened with some, scrolled up,
   * covered) stays where it is (C8).
   */
  private followReadMarker(id: ConversationId, seq: number): void {
    const { conversations, ui } = this.deps.stores;
    const marker = ui.getState().unreadMarkers[id];
    if (marker === undefined || marker !== conversations.getState().readCursors[id]) return;
    const unread = conversations.getState().unread[id];
    if (unread && (unread.count > 0 || unread.mentions > 0)) return;
    ui.getState().setUnreadMarker(id, seq);
  }

  private async updateMessage(
    conversationId: ConversationId,
    id: MessageId,
    fn: (m: Message) => Message,
  ): Promise<void> {
    const updated = await this.deps.repository.update(id, fn);
    if (!updated) {
      // The target isn't stored yet (out of order, or a race with our own
      // send before commitOutgoing): park it instead of dropping it, unless
      // it's a disappearing message we already purged — that tombstone must
      // not be undone by a late op.
      if (!this.expiry.hasPurged(id)) this.pendingOps.hold(id, fn, this.deps.clock.now());
      return;
    }
    this.deps.stores.messages.getState().update(conversationId, id, fn);
    // Keep the sidebar preview in step with edits/deletions of the newest message.
    followPreview(this.deps.stores.conversations, conversationId, id, fn);
  }

  /**
   * A reaction. Someone else's reaction to a message of the user's own is
   * news, as on Signal Desktop: it is kept unread until the chat is read (and
   * the user's other devices are told, so the phone drops its notification),
   * and announced (`reactionActivity`). Reading it at once when the user is
   * looking at the chat is what stops the phone from announcing it at all.
   */
  private async onReaction(e: BackendEvents['reaction'], live: boolean): Promise<void> {
    // One emoji only: whatever the backend, free text never becomes a reaction.
    if (!isReactionEmoji(e.reaction.emoji)) return;
    const id = messageId(e.targetAuthorId, e.targetSentAt);
    if (e.remove) this.reactionWatch.noteRemoved(id, e.reaction.authorId);
    const before = await this.deps.repository.get(id);
    await this.updateMessage(e.conversationId, id, (m) =>
      // A late reaction to a message deleted for everyone has nothing to attach to.
      // A reaction can't reach into a chat it was not sent to, so it is ignored there too.
      m.deleted || m.conversationId !== e.conversationId ? m : reactTo(m, e.reaction, e.remove),
    );
    const selfId = this.selfId();
    const actorId = e.reaction.authorId;
    if (!before) {
      // Not stored yet: the reaction was parked; it counts once its target turns up.
      if (selfId !== undefined && e.targetAuthorId === selfId && actorId !== selfId)
        this.parkReaction(id, e, live);
      return;
    }
    if (selfId === undefined || before.conversationId !== e.conversationId || before.deleted)
      return;
    if (actorId === selfId) {
      // Made on another device: it counts for the quick reactions as one made here does.
      if (!e.remove && !before.reactions.some((r) => r.emoji === e.reaction.emoji))
        this.deps.stores.local.getState().noteReactionUsed(e.reaction.emoji);
      return;
    }
    if (before.authorId !== selfId) return;
    const previous = before.reactions.find((r) => r.authorId === actorId);
    const message = (await this.deps.repository.get(id)) ?? before;
    const base = {
      message,
      actorId,
      emoji: e.reaction.emoji,
      at: e.reaction.at,
      live,
      ...(e.serverAt !== undefined ? { serverAt: e.serverAt } : {}),
    };
    if (e.remove) {
      // Taking back what was never there (or already replaced) changes nothing.
      if (previous?.emoji !== e.reaction.emoji) return;
      // Nothing left to read for that message: no sync for it later.
      if (!hasOthersActivity(message, selfId))
        this.deps.stores.local.getState().dropUnreadActivity(message.sentAt);
      this.events.emit('reactionActivity', { kind: 'unreact', ...base });
      return;
    }
    // The same reaction again (a re-delivery) is not news.
    if (previous?.emoji === e.reaction.emoji) return;
    await this.noteActivity(before);
    this.events.emit('reactionActivity', { kind: 'react', ...base });
  }

  /**
   * A message of ours sent from here was acknowledged: reactions that beat that (already applied
   * to it) count as news, as they do for a message synced from the phone.
   */
  replaySentReactions(message: Message): void {
    if (this.parkedReactions.length > 0)
      this.enqueue('sentReactions', () => this.replayParkedReactions(message, true));
    if (this.parkedPollOps.length > 0 && message.poll)
      this.enqueue('sentPollOps', () => this.replayParkedPollOps(message, true));
  }

  /** Reactions to the user's messages that beat the message (see `replayParkedReactions`). */
  private parkedReactions: {
    id: MessageId;
    e: BackendEvents['reaction'];
    live: boolean;
    at: number;
  }[] = [];

  private parkReaction(id: MessageId, e: BackendEvents['reaction'], live: boolean): void {
    const now = this.deps.clock.now();
    this.parkedReactions = this.parkedReactions.filter((p) => now - p.at <= PENDING_OPS_TTL_MS);
    this.parkedReactions.push({ id, e, live, at: now });
    if (this.parkedReactions.length > PENDING_OPS_MAX) this.parkedReactions.shift();
  }

  /**
   * The message a reaction was waiting for has arrived (the parked reaction is
   * already applied to it): count it as news like a reaction that came after,
   * unless it has since been taken back or replaced, or has gone stale.
   */
  private async replayParkedReactions(message: Message, live: boolean): Promise<void> {
    const now = this.deps.clock.now();
    this.parkedReactions = this.parkedReactions.filter((p) => now - p.at <= PENDING_OPS_TTL_MS);
    const mine = this.parkedReactions.filter((p) => p.id === message.id);
    if (mine.length === 0) return;
    this.parkedReactions = this.parkedReactions.filter((p) => p.id !== message.id);
    // Each person's last word.
    const last = new Map<string, (typeof mine)[number]>();
    for (const p of mine) last.set(p.e.reaction.authorId, p);
    for (const { e, live: parkedLive } of last.values()) {
      const actorId = e.reaction.authorId;
      if (
        e.remove ||
        e.conversationId !== message.conversationId ||
        !message.reactions.some((r) => r.authorId === actorId && r.emoji === e.reaction.emoji)
      )
        continue;
      await this.noteActivity(message);
      this.events.emit('reactionActivity', {
        kind: 'react',
        message,
        actorId,
        emoji: e.reaction.emoji,
        at: e.reaction.at,
        live: live && parkedLive,
        ...(e.serverAt !== undefined ? { serverAt: e.serverAt } : {}),
      });
    }
  }

  /**
   * Records an unseen reaction or vote on one of the user's messages, and
   * reads it straight away while the user is looking at the chat.
   */
  private async noteActivity(target: Message): Promise<void> {
    const id = target.conversationId;
    this.deps.stores.local.getState().noteUnreadActivity(id, target.sentAt);
    if (this.isViewing(id)) await this.readState.markReadLocally(id);
  }

  /**
   * A vote on a poll. Like the other message operations it is parked when
   * the poll isn't stored yet. It only ever applies to a poll in the
   * conversation it was sent to, so a vote can't reach into another chat.
   */
  private async onPollVote(e: BackendEvents['pollVote'], live: boolean): Promise<void> {
    const id = messageId(e.targetAuthorId, e.targetSentAt);
    const vote = {
      voterId: e.voterId,
      optionIndexes: e.optionIndexes,
      voteCount: e.voteCount,
      at: e.at,
    };
    const apply = (m: Message): Message =>
      m.conversationId === e.conversationId ? applyPollVote(m, vote) : m;
    const before = await this.deps.repository.get(id);
    // Nothing would change (a stale, invalid or too-late vote): nothing to store or announce.
    if (before && apply(before) === before) return;
    await this.updateMessage(e.conversationId, id, apply);
    const selfId = this.selfId();
    if (!before) {
      // Not stored yet: the vote was parked; it counts once its poll turns up.
      this.parkPollOp({ id, kind: 'vote', vote: e, live });
      return;
    }
    if (selfId === undefined) return;
    // Only a changed choice is news: the same set re-sent with a higher count is not.
    const previous = before.poll?.votes.find((v) => v.voterId === e.voterId);
    if (previous !== undefined && sameChoice(previous.optionIndexes, e.optionIndexes)) return;
    // Only someone else voting on a poll of ours is news, and only a vote that chooses something.
    if (before.authorId === selfId && e.voterId !== selfId && e.optionIndexes.length > 0) {
      const message = await this.deps.repository.get(id);
      if (message) {
        await this.noteActivity(before);
        this.events.emit('pollActivity', {
          kind: 'vote',
          message,
          actorId: e.voterId,
          live,
          ...(e.serverAt !== undefined ? { serverAt: e.serverAt } : {}),
        });
      }
    }
  }

  /** Votes and ends that beat their poll (see `replayParkedPollOps`); bounded like `parkedReactions`. */
  private parkedPollOps: (ParkedPollOp & { at?: number })[] = [];

  private parkPollOp(op: ParkedPollOp): void {
    const now = this.deps.clock.now();
    this.parkedPollOps = this.parkedPollOps.filter((p) => now - (p.at ?? 0) <= PENDING_OPS_TTL_MS);
    this.parkedPollOps.push({ ...op, at: now });
    if (this.parkedPollOps.length > PENDING_OPS_MAX) this.parkedPollOps.shift();
  }

  /**
   * The poll some votes or an end were waiting for has arrived (they are
   * already applied to it): what was news is news now. A vote counts as news
   * only if it is still the voter's answer in the stored poll; an end writes
   * its line and is reported, once.
   */
  private async replayParkedPollOps(message: Message, live: boolean): Promise<void> {
    const now = this.deps.clock.now();
    this.parkedPollOps = this.parkedPollOps.filter((p) => now - (p.at ?? 0) <= PENDING_OPS_TTL_MS);
    const mine = this.parkedPollOps.filter((p) => p.id === message.id);
    if (mine.length === 0) return;
    this.parkedPollOps = this.parkedPollOps.filter((p) => p.id !== message.id);
    const selfId = this.selfId();
    const lastVote = new Map<string, BackendEvents['pollVote']>();
    for (const op of mine) if (op.kind === 'vote') lastVote.set(op.vote.voterId, op.vote);
    for (const op of mine) {
      if (op.kind !== 'vote' || lastVote.get(op.vote.voterId) !== op.vote) continue;
      const e = op.vote;
      const current = message.poll?.votes.find((v) => v.voterId === e.voterId);
      if (
        message.conversationId !== e.conversationId ||
        message.authorId !== selfId ||
        e.voterId === selfId ||
        e.optionIndexes.length === 0 ||
        current?.voteCount !== e.voteCount
      )
        continue;
      await this.noteActivity(message);
      this.events.emit('pollActivity', {
        kind: 'vote',
        message,
        actorId: e.voterId,
        live: live && op.live,
        ...(e.serverAt !== undefined ? { serverAt: e.serverAt } : {}),
      });
    }
    for (const op of mine) {
      if (op.kind !== 'end') continue;
      if (message.conversationId !== op.end.conversationId || message.poll?.ended !== true)
        continue;
      await this.announcePollEnd(op.end, message.poll.question, live && op.live);
      break;
    }
  }

  /**
   * A pin or unpin. Pinning also writes Signal's "X pinned a message" line,
   * with a button to the message, once; like Desktop it needs the pinned
   * message to be stored in this chat, and unpinning writes nothing.
   */
  private async onPinned(e: BackendEvents['messagePinned'], live: boolean): Promise<void> {
    const id = messageId(e.targetAuthorId, e.targetSentAt);
    const before = e.pinned ? await this.deps.repository.get(id) : undefined;
    await this.updateMessage(e.conversationId, id, (m) => {
      if (e.pinned) return m.deleted ? m : { ...m, pinned: true };
      const { pinned: _pinned, ...rest } = m;
      return rest;
    });
    if (!before || before.conversationId !== e.conversationId || before.deleted) return;
    const { stores, clock } = this.deps;
    const name =
      e.by === this.selfId()
        ? 'You'
        : stripBidiControls(stores.contacts.getState().byId[e.by]?.name ?? UNKNOWN_CONTACT_NAME);
    await this.onMessage(
      {
        id: systemMessageId(e.by, e.at, 'pin'),
        conversationId: e.conversationId,
        authorId: e.by,
        sentAt: e.at,
        receivedAt: clock.now(),
        body: '',
        ranges: [],
        attachments: [],
        reactions: [],
        status: 'sent',
        kind: 'system',
        systemText: pinnedText(name),
        systemAction: { kind: 'go-to-message', messageId: id },
      },
      live,
    );
  }

  /**
   * A poll being ended. Only its author can end it, so the poll is the one
   * written by whoever sent this. The conversation gets Signal's "X ended
   * the poll" line, once, when the end is first applied.
   */
  private async onPollTerminate(e: BackendEvents['pollTerminate'], live: boolean): Promise<void> {
    const id = messageId(e.authorId, e.targetSentAt);
    const apply = (m: Message): Message =>
      m.conversationId === e.conversationId ? applyPollTerminate(m, e.at) : m;
    const before = await this.deps.repository.get(id);
    if (before && apply(before) === before) return;
    await this.updateMessage(e.conversationId, id, apply);
    if (!before) {
      // Not stored yet: the end was parked; its line and news come once the poll turns up.
      this.parkPollOp({ id, kind: 'end', end: e, live });
      return;
    }
    const question = before.poll?.question;
    if (before.conversationId !== e.conversationId || question === undefined) return;
    await this.announcePollEnd(e, question, live);
  }

  /** "X ended the poll: …" in the chat, and the news of it for someone else's poll. */
  private async announcePollEnd(
    e: BackendEvents['pollTerminate'],
    question: string,
    live: boolean,
  ): Promise<void> {
    const id = messageId(e.authorId, e.targetSentAt);
    const { stores, clock } = this.deps;
    const selfId = this.selfId();
    const name =
      e.authorId === selfId
        ? 'You'
        : (stores.contacts.getState().byId[e.authorId]?.name ?? UNKNOWN_CONTACT_NAME);
    await this.onMessage(
      {
        id: systemMessageId(e.authorId, e.at, 'poll-end'),
        conversationId: e.conversationId,
        authorId: e.authorId,
        sentAt: e.at,
        receivedAt: clock.now(),
        body: '',
        ranges: [],
        attachments: [],
        reactions: [],
        status: 'sent',
        kind: 'system',
        systemText: pollEndedText(name, question),
      },
      live,
    );
    const message = await this.deps.repository.get(id);
    if (message && e.authorId !== selfId)
      this.events.emit('pollActivity', {
        kind: 'end',
        message,
        actorId: e.authorId,
        live,
        ...(e.serverAt !== undefined ? { serverAt: e.serverAt } : {}),
      });
  }

  private async removeContent(
    conversationId: ConversationId,
    id: MessageId,
    deletedBy?: string,
  ): Promise<void> {
    const before = await this.deps.repository.get(id);
    if (!before) {
      if (!this.expiry.hasPurged(id)) {
        this.pendingOps.hold(id, (m) => applyDelete(m, deletedBy), this.deps.clock.now());
      }
      return;
    }
    await this.updateMessage(conversationId, id, (m) => applyDelete(m, deletedBy));
    // The delete took its attachments with it.
    this.deps.releaseAttachments?.([before]);
    const selfId = this.selfId();
    if (selfId) this.deps.stores.conversations.getState().applyRemoval(before, selfId);
    this.announceRemoved(before);
  }

  /**
   * A message is gone (deleted for everyone, or expired): whatever was said
   * about it stops applying: its unread reactions and votes, and a
   * notification that quotes it (`messageRemoved`).
   */
  private announceRemoved(message: Message): void {
    if (message.authorId === this.selfId())
      this.deps.stores.local.getState().dropUnreadActivity(message.sentAt);
    this.events.emit('messageRemoved', { message });
  }

  private async onReceipt(e: BackendEvents['receipt']): Promise<void> {
    const selfId = this.selfId();
    if (!selfId) return;
    const status = RECEIPT_STATUS[e.type];
    for (const sentAt of e.sentAts) {
      const id = messageId(selfId, sentAt);
      const advance = (m: Message): Message => {
        const next = advanceStatus(m.status, status);
        // Narrowed by RECEIPT_STATUS's range: every value it maps to is
        // 'delivered' or 'read', never 'pending'/'sent'/'failed'.
        const receipts =
          status === 'delivered' || status === 'read'
            ? applyRecipientReceipt(m.receipts, e.authorId, status, this.deps.clock.now())
            : m.receipts;
        if (next === m.status && receipts === m.receipts) return m;
        return { ...m, status: next, ...(receipts ? { receipts } : {}) };
      };
      const updated = await this.deps.repository.update(id, advance);
      if (!updated) {
        // Our send hasn't been acknowledged yet; SendService applies this on reconcile.
        this.receipts.hold(sentAt, e.authorId, status, this.deps.clock.now());
        continue;
      }
      this.deps.stores.messages.getState().update(updated.conversationId, id, advance);
    }
  }

  // ─── Timers ────────────────────────────────────────────────────────────

  private schedulePrune(): void {
    this.pruneTimer?.();
    this.pruneTimer = null;
    const next = this.deps.stores.typing.getState().prune(this.deps.clock.now());
    if (next === undefined) return;
    this.pruneTimer = this.deps.scheduler.setTimeout(() => {
      this.pruneTimer = null;
      this.schedulePrune();
    }, next - this.deps.clock.now());
  }
}

/** Whether anyone else's reaction or vote is still on the user's message. */
function hasOthersActivity(message: Message, selfId: string): boolean {
  return (
    message.reactions.some((r) => r.authorId !== selfId) ||
    (message.poll?.votes.some((v) => v.voterId !== selfId && v.optionIndexes.length > 0) ?? false)
  );
}

/**
 * Whether the conversation's open window shows a send of ours still in flight. A failed row
 * doesn't count: it never settles by itself, and messages sent from the phone meanwhile must
 * still move the preview.
 */
function hasPendingRow(stores: Stores, conversationId: ConversationId): boolean {
  const window = stores.messages.getState().windows[conversationId];
  if (!window) return false;
  return window.ids.some((id) => isPendingMessageId(id) && window.byId[id]?.status === 'pending');
}

/** Whether two answers choose the same set of options (order does not matter). */
function sameChoice(a: readonly number[], b: readonly number[]): boolean {
  return a.length === b.length && a.every((i) => b.includes(i));
}

type ParkedPollOp =
  | { id: MessageId; kind: 'vote'; vote: BackendEvents['pollVote']; live: boolean }
  | { id: MessageId; kind: 'end'; end: BackendEvents['pollTerminate']; live: boolean };
