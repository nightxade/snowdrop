/**
 * Composition root: the only place that knows which concrete backend,
 * repository and plugins are in use. Everything else receives its
 * dependencies explicitly, which keeps core/ testable and adapters swappable.
 * Transports are registered in `backends.ts`, the plugin host's services are
 * in `pluginHost.ts` and the headless core commands in `coreCommands.ts`.
 */
import type { ChatBackend, DesktopAdmin, OutgoingLinkPreview, StorageAdmin } from '@/core/backend';
// Type-only: the adapter itself is loaded on demand (its own chunk).
import type { FetchLike } from '@/core/backend/signal-cli';
import { type CommandRegistry, isMacPlatform, KeybindDispatcher } from '@/core/commands';
import type { ConversationId, Message } from '@/core/domain';
import {
  createLogger,
  ignore,
  systemClock,
  systemScheduler,
  type Cancel,
  type Clock,
  type LogAdmin,
  type Scheduler,
  type Unsubscribe,
} from '@/core/lib';
import {
  APPEARANCE_BOOT_KEY,
  bindPersistence,
  defaultStorage,
  loadVersioned,
  type HydratedKeyValue,
  type KeyValueStorage,
  type MessageRepository,
  type PersistenceBinding,
  type Subscribable,
  type VersionedSchema,
} from '@/core/persistence';
import { BUILTIN_PLUGINS, PluginRuntime, Registries } from '@/core/plugins';
import {
  browserNotificationApi,
  exportHistory,
  HistoryImportService,
  SentMarkers,
  DeletedMessages,
  HistoryService,
  NotificationService,
  PendingOpsBuffer,
  ReactionWatch,
  ReceiptBuffer,
  GroupService,
  IdentityService,
  ReadStateService,
  PhonePrivacyService,
  ConversationDirectory,
  AttachmentCleanup,
  ExpiryService,
  AccountSnapshot,
  ProfileService,
  MessageRequestService,
  SendService,
  PostConnect,
  SyncService,
  type NotificationApi,
} from '@/core/services';
import {
  createSettingsSchema,
  createStores,
  defaultSettings,
  localSchema,
  mergeLocalData,
  nextMuteEnd,
  mergeSpacesData,
  parseSettings,
  selectLocalData,
  selectPrivateSettingsData,
  selectSettingsData,
  selectSpacesData,
  settingsSchema as baseSettingsSchema,
  spacesSchema,
  totalUnread,
  uiSelectors,
  type PrivateSettingsData,
  type SettingsState,
  type Stores,
} from '@/core/stores';
import type { ConfigSnapshot, ConfigTierPort } from '@/core/configTier';
import { applyAppearance, toTheme, type ThemeDocument } from '@/core/themes';
import { focusConversation, signOutFlowFor, signOutLabel, type AppAdmin } from '@/ui/hooks';
import { withUiPlugins } from '@/ui/plugins';
import {
  BackendRegistry,
  BUILTIN_BACKENDS,
  connectBackend,
  DEFAULT_BACKEND,
  type BackendRegistration,
} from './backends';
import { ConfigSync } from './configTier/ConfigSync';
import { registerCoreCommands } from './coreCommands';
import {
  accountDataKeys,
  accountOfScope,
  migrateLegacyScope,
  rebindScopedStore,
  ScopedBindings,
  scopedSchema,
  scopeFor,
} from './dataScope';
import { openChatFollowsSpace } from './openChatFollowsSpace';
import { installStallDetector } from './perf';
import { createPluginHost } from './pluginHost';
import { registerCoreStatusItems } from './statusItems';
import { markAllRead } from './markAllRead';
import { UnreadSync, unreadInputsChanged } from './unreadSync';
import { trackUserInput } from './userInput';
import {
  desktopAdmin,
  desktopLogAdmin,
  desktopLinkPreviewFetch,
  desktopNotificationApi,
  desktopClipboardFiles,
  desktopSetCloseToTray,
  desktopSetUnread,
  onDesktopMarkAllRead,
  desktopStorageAdmin,
  installDesktopLinks,
  isTauri,
} from './platform';

/**
 * A plaintext-named, but storage-encrypted (it goes through the same
 * `storage` every other persisted key does — see `HydratedKeyValue`), flag
 * set when sign-out's `clearHistory()` fails after the vault has already
 * been signed out of (docs/agents/ENCRYPTION.md, "Sign out"): the next boot unlocks
 * with the same key, so the old account's cache would otherwise survive.
 * `start()` below honours it before connecting.
 */
/** How long quitting waits for aborted sends to record their outcome (the exit handshake allows 2 s). */
const ABORT_SETTLE_MS = 500;
/** How long after a change the chats shown are saved for a start with a refused account. */
const SNAPSHOT_DELAY_MS = 30_000;
const PENDING_HISTORY_CLEAR_KEY = 'snowdrop.pendingHistoryClear';

export interface SnowdropOptions {
  storage?: KeyValueStorage;
  /** Where themes are applied; omit for headless use (tests). */
  document?: ThemeDocument;
  clock?: Clock;
  scheduler?: Scheduler;
  /** Mock network latency in ms. */
  mockLatencyMs?: number;
  /** Scroll-performance harness only (`?mockBulkMessages=`): see `MockBackendOptions.bulkMessages`. */
  mockBulkMessages?: number;
  /** signal-cli transport override (tests). */
  fetch?: FetchLike;
  /** The link preview fetcher where there is no desktop side (the journey build, tests). */
  linkPreviewFetch?: Snowdrop['linkPreviewFetch'];
  /** Message repository override (tests); defaults per backend. */
  repository?: MessageRepository;
  /** Desktop notifications (tests inject a fake); defaults to the browser's (native in the desktop app). */
  notificationApi?: NotificationApi;
  /**
   * Safe mode (`?safe=1`; `snowdrop --safe` in the desktop app): imported themes and
   * Custom CSS are not applied and no plugin runs, so a broken one can always be
   * removed or turned off. Stored plugin choices are kept.
   */
  safeMode?: boolean;
  /** The transports to choose from (tests); defaults to `BUILTIN_BACKENDS`. */
  backends?: BackendRegistry;
  /**
   * The plain config tier (docs/agents/ENCRYPTION.md, "Two tiers"): the desktop app passes the folder it
   * has read, and the settings that cannot name a person, conversation or message then live in its
   * files, not in `storage`. Omitted in the browser build, which keeps every setting in storage.
   */
  configTier?: {
    port: ConfigTierPort;
    /** What was read (and migrated) before this instance was built. */
    snapshot: ConfigSnapshot;
    /** One-time notices from the migration. */
    notices?: readonly string[];
  };
}

export interface Snowdrop {
  stores: Stores;
  backend: ChatBackend;
  /** Every registered transport; `backend` is the one this instance runs on. */
  backends: BackendRegistry;
  repository: MessageRepository;
  registries: Registries;
  commands: CommandRegistry;
  keybinds: KeybindDispatcher;
  plugins: PluginRuntime;
  sync: SyncService;
  /** Marking read, read receipts and read syncs, the unread recount. */
  readState: ReadStateService;
  /** The phone's privacy settings: read, change, and the hand-off of held receipts. */
  phonePrivacy: PhonePrivacyService;
  /** The user's own name, about and photo. */
  profile: ProfileService;
  /** Disappearing messages: the purge, tombstones and history countdowns. */
  expiry: ExpiryService;
  send: SendService;
  /** Accept, delete, block and unblock a message request. */
  requests: MessageRequestService;
  /** Edit, make and leave groups. */
  groups: GroupService;
  /** Safety numbers: view, verify, clear, approve a changed key. */
  identity: IdentityService;
  history: HistoryService;
  /** The one-time background import of the whole history archive (Settings → Data & storage). */
  historyImport: HistoryImportService;
  /** Resolves with the concrete adapter once its chunk has loaded (dev tools, tests). */
  backendReady: Promise<ChatBackend>;
  notifications: NotificationService;
  /** Gesture-triggered native paste fallback; null in browsers. */
  readClipboardFiles: (() => Promise<File[]>) | null;
  /** Settings → Behaviour → "Link previews" (desktop only); null in browsers. */
  linkPreviewFetch:
    ((url: string, signal?: AbortSignal) => Promise<OutgoingLinkPreview | undefined>) | null;
  admin: AppAdmin;
  /** The desktop app's signal-cli management; null in the browser. */
  desktop: DesktopAdmin | null;
  /**
   * Encrypted storage (docs/agents/ENCRYPTION.md): Settings → Privacy & security's
   * recovery key, passphrase, keyring and erase controls. The same admin
   * `StorageGate` used to unlock before this instance existed; null in the
   * browser, where there's no vault.
   */
  storageAdmin: StorageAdmin | null;
  /** Settings → Data & storage → Diagnostics (the on-disk log + verbose floor); null in the browser. */
  logs: LogAdmin | null;
  /** True when started in safe mode (custom themes, Custom CSS and plugins off). */
  readonly safeMode: boolean;
  /** Connects, syncs and starts plugins. Safe to call again after a failed start (retry). */
  start(): Promise<void>;
  /** Starts over on the link that `backend.relink` just made. */
  relinked(): Promise<void>;
  /** Writes debounced persisted state now (call on page hide). */
  flush(): void;
  /** Writes pending settings to the config folder and waits for it (the close handshake). */
  flushConfig(): Promise<void>;
  /**
   * The app is quitting: stops waiting on in-flight sends, link steps, history
   * pages and downloads. A send that was aborted ends as "may have sent".
   * Resolves once aborted sends have recorded that (bounded, so a stuck one
   * cannot hold up quitting). Final; `dispose()` aborts too.
   */
  abortInFlight(): Promise<void>;
  dispose(): Promise<void>;
}

export function createSnowdrop(options: SnowdropOptions = {}): Snowdrop {
  const storage = options.storage ?? defaultStorage();
  const clock = options.clock ?? systemClock;
  const scheduler = options.scheduler ?? systemScheduler;
  const cleanups: Unsubscribe[] = [];

  const backends = options.backends ?? new BackendRegistry(BUILTIN_BACKENDS);
  // A stored kind this build doesn't register parses as "not chosen yet".
  const settingsSchema = createSettingsSchema({ isBackendKind: (kind) => backends.has(kind) });
  const settings = loadVersioned(storage, settingsSchema);

  // Spaces and local state (core/stores/spaces.ts, core/stores/local.ts) are
  // scoped per backend/account (src/app/dataScope.ts): the demo seeds its
  // own example spaces, and without scoping they — and anything the user
  // did locally while trying it out — would reappear under a real signal-cli
  // account once connected (and vice versa). The registration, not the
  // stored `connection.backend`, decides the scope: an unregistered kind
  // falls back to the demo (`pickBackend`), and the scope must match.
  // `connection.account` is set once signal-cli reports it; `desktop.account`
  // (the spawn-mode `-a` flag) is a usable hint before that, in the common
  // case where it's already configured to the account that will connect.
  const registration = pickBackend(backends, settings.connection.backend);
  let currentScope = scopeFor(
    registration.kind,
    settings.connection.account ?? (settings.connection.desktop.account || null),
  );
  // Runs once: moves data written before scoping existed to the right scope.
  migrateLegacyScope(storage, spacesSchema, currentScope, mergeSpacesData);
  migrateLegacyScope(storage, localSchema, currentScope, mergeLocalData);

  const stores = createStores({
    settings,
    spaces: loadVersioned(storage, scopedSchema(spacesSchema, currentScope)),
    local: loadVersioned(storage, scopedSchema(localSchema, currentScope)),
  });
  // Drafts change per keystroke: coalesce those writes.
  const debounce = {
    ms: 400,
    schedule: (fn: () => void, ms: number) => scheduler.setTimeout(fn, ms),
  };
  // A write storage refuses (full, blocked) tells the user once per session: drafts and settings
  // go on working in memory, and saying it on every keystroke would only be noise. Writes a flow
  // waits for (`admin.persist`) report their failure to that flow instead.
  let saveFailureReported = false;
  const reportSaveFailure = (): void => {
    if (saveFailureReported) return;
    saveFailureReported = true;
    stores.ui.getState().pushToast({
      message: 'Couldn’t save your changes: storage is full or blocked.',
      kind: 'error',
      source: 'core',
    });
  };
  if (isHydrated(storage)) cleanups.push(storage.onWriteError(reportSaveFailure));
  // The plain config tier (docs/agents/ENCRYPTION.md, "Two tiers"): read before this point and applied now,
  // before anything reads the settings. From here the settings that cannot name a person,
  // conversation or message are written to the config folder, and `storage` holds only the rest.
  let configSync: ConfigSync | null = null;
  if (options.configTier) {
    const tier = options.configTier;
    const sync = new ConfigSync({
      settings: stores.settings,
      port: tier.port,
      scheduler,
      notify: (message) => {
        stores.ui.getState().pushToast({ message, kind: 'error', source: 'core' });
      },
    });
    configSync = sync;
    sync.applyInitial(tier.snapshot);
    for (const message of tier.notices ?? [])
      stores.ui.getState().pushToast({ message, kind: 'info', source: 'core' });
    cleanups.push(() => {
      sync.dispose();
    });
    void sync.start().catch((error: unknown) => {
      createLogger('app').error('the config folder is not being watched', error);
    });
  }
  const settingsBinding = options.configTier
    ? bindPrivateSettings(stores.settings, storage, reportSaveFailure)
    : bindPersistence(
        stores.settings,
        storage,
        settingsSchema,
        selectSettingsData,
        undefined,
        reportSaveFailure,
      );
  // Spaces and local state bindings have one owner: `rebindToAccount` below
  // replaces them when a signal-cli account becomes known after boot, and the
  // owner disposes the previous ones first, so flush/persist/stopPersistence
  // and sign-out always reach every live binding and nothing writes under an
  // old scope.
  const scoped = new ScopedBindings<'spaces' | 'local'>();
  scoped.replace('spaces', () =>
    bindPersistence(
      stores.spaces,
      storage,
      scopedSchema(spacesSchema, currentScope),
      selectSpacesData,
      undefined,
      reportSaveFailure,
    ),
  );
  const bindLocal = (): PersistenceBinding =>
    bindPersistence(
      stores.local,
      storage,
      scopedSchema(localSchema, currentScope),
      selectLocalData,
      debounce,
      reportSaveFailure,
    );
  scoped.replace('local', bindLocal);
  let persistenceStopped = false;
  // Set by erase and dispose: unlike clearing the account's data, those are not undone.
  let persistenceEnded = false;
  /** Writes what is pending; throws if storage refuses any of it (every binding is tried). */
  const flushBindingsStrictly = (): void => {
    let failure: { error: unknown } | null = null;
    for (const flush of [
      () => {
        settingsBinding.flush();
      },
      () => {
        scoped.flush();
      },
    ]) {
      try {
        flush();
      } catch (error) {
        failure ??= { error };
      }
    }
    if (failure) throw failure.error;
  };
  const flushBindings = (): void => {
    try {
      flushBindingsStrictly();
    } catch (error) {
      reportSaveFailure();
      ignore(error, 'already logged by the binding; the user is told once');
    }
  };
  const disposeBindings = (): void => {
    settingsBinding.dispose();
    scoped.dispose();
  };

  /**
   * Runtime account discovery: signal-cli reports the account asynchronously
   * (`onAccountSelected` in app/backends.ts), which can be after spaces/local
   * were already loaded under a pending placeholder scope (`dataScope.ts`).
   * When that happens, this moves their persistence to the account's own
   * scope, folding in anything written under the placeholder in the
   * meantime rather than losing it (`rebindScopedStore`'s doc comment has
   * the merge rule). A no-op if the account matches the scope already in
   * use (e.g. `desktop.account` already hinted it correctly at boot).
   */
  const rebindToAccount = (accountId: string): void => {
    if (persistenceStopped) return;
    const nextScope = scopeFor(registration.kind, accountId);
    if (nextScope === currentScope) return;
    const previousScope = currentScope;
    currentScope = nextScope;
    // Each previous binding is disposed (flushed, unsubscribed) before its
    // replacement is made, so it can't write again, nor re-create the
    // placeholder key the rebind removes.
    scoped.replace('spaces', () =>
      rebindScopedStore({
        store: stores.spaces,
        storage,
        schema: spacesSchema,
        select: selectSpacesData,
        scope: nextScope,
        previousScope,
        merge: mergeSpacesData,
        onError: reportSaveFailure,
      }),
    );
    scoped.replace('local', () =>
      rebindScopedStore({
        store: stores.local,
        storage,
        schema: localSchema,
        select: selectLocalData,
        scope: nextScope,
        previousScope,
        merge: mergeLocalData,
        debounce,
        onError: reportSaveFailure,
      }),
    );
  };

  // A plaintext mirror of theme/shell (the encrypted-storage bootstrap
  // allow-list, docs/agents/ENCRYPTION.md "Web cache"): the setup/unlock screens
  // can read it straight from storage, before any vault is open, to paint
  // themselves in the user's theme instead of flashing the default one.
  let lastAppearanceBoot: string | undefined;
  const writeAppearanceBoot = (appearance: { themeId: string; shell: string }): void => {
    const next = JSON.stringify({
      themeId: appearance.themeId,
      shell: appearance.shell,
    });
    if (next === lastAppearanceBoot) return;
    try {
      storage.setItem(APPEARANCE_BOOT_KEY, next);
      lastAppearanceBoot = next;
    } catch (error) {
      // Only the boot screens' colours: a refusal must not break the settings change that caused it.
      ignore(error, 'storage refused the boot mirror; the user is told once below');
      reportSaveFailure();
    }
  };
  writeAppearanceBoot(stores.settings.getState().appearance);
  cleanups.push(
    stores.settings.subscribe((s, prev) => {
      if (s.appearance !== prev.appearance) writeAppearanceBoot(s.appearance);
    }),
  );

  // A chat moved to another space (or out of its space) while open stays open and is found open there.
  cleanups.push(openChatFollowsSpace(stores));

  // Settings → Data & storage → Diagnostics: desktop-only (null in the
  // browser, where there's no on-disk log or Rust-side verbose floor).
  const logs: LogAdmin | null = isTauri() ? desktopLogAdmin() : null;
  // Applied at boot with whatever was persisted, and again on every change
  // below — covers a toggle from the Diagnostics page as well as settings
  // arriving from an import or a reset.
  void logs?.setVerbose(stores.settings.getState().behaviour.verboseLogging);
  cleanups.push(
    stores.settings.subscribe((s, prev) => {
      if (s.behaviour.verboseLogging !== prev.behaviour.verboseLogging)
        void logs?.setVerbose(s.behaviour.verboseLogging);
    }),
  );

  // Tray badge, taskbar/dock badge and window title (desktop only;
  // src-tauri/src/tray.rs). `unreadSync` debounces and only sends on
  // change; `totalUnread` is the same total the TUI shell's own status
  // line uses (muted chats excluded — core/stores/views.ts).
  if (isTauri()) {
    const unreadSync = new UnreadSync(
      scheduler,
      () => {
        const { unread, byId } = stores.conversations.getState();
        const local = stores.local.getState().conversations;
        return totalUnread(unread, local, Object.keys(byId) as ConversationId[], clock.now());
      },
      ({ count, mentions }) => {
        desktopSetUnread(count, mentions);
      },
      undefined,
      // A timed mute ending changes the total with no store change: re-count when the earliest ends.
      {
        now: () => clock.now(),
        next: () => nextMuteEnd(stores.local.getState().conversations, clock.now()),
      },
    );
    unreadSync.flush();
    cleanups.push(
      stores.conversations.subscribe((s, prev) => {
        if (s.unread !== prev.unread || s.byId !== prev.byId) unreadSync.notify();
      }),
      stores.local.subscribe((s, prev) => {
        if (unreadInputsChanged(prev.conversations, s.conversations)) unreadSync.notify();
      }),
      () => {
        unreadSync.dispose();
      },
    );

    // Mirrors Settings → Behaviour's "Keep running in the tray" into Rust,
    // which decides hide-vs-quit at the main window's close — Rust has no
    // access to this store itself.
    desktopSetCloseToTray(stores.settings.getState().behaviour.closeToTray);
    cleanups.push(
      stores.settings.subscribe((s, prev) => {
        if (s.behaviour.closeToTray !== prev.behaviour.closeToTray)
          desktopSetCloseToTray(s.behaviour.closeToTray);
      }),
    );
  }

  const appLog = createLogger('app');
  const reportError = (error: unknown, context: string): void => {
    appLog.error(context, error);
  };

  // The transport is chosen once per instance; switching means a new instance
  // (a reload) — `registration` was already resolved above, to pick spaces/
  // local's initial scope before loading them.
  // One controller for the session: `dispose()` aborts it, so quitting doesn't
  // wait for a slow send, history page or download (the bounded waits in
  // `SyncService.stop` still cover everything else).
  const shutdown = new AbortController();
  const { backend, ready, repository } = connectBackend(
    registration,
    {
      clock,
      scheduler,
      storage,
      connection: stores.settings.getState().connection,
      updateConnection: (patch) => {
        stores.settings.getState().update('connection', patch);
        // The only patch signal-cli sends through here is the account it
        // discovered (`onAccountSelected`); rebind spaces/local to it.
        if (patch.account) rebindToAccount(patch.account);
      },
      overrides: {
        ...(options.fetch ? { fetch: options.fetch } : {}),
        ...(options.mockLatencyMs === undefined ? {} : { mockLatencyMs: options.mockLatencyMs }),
        ...(options.mockBulkMessages === undefined
          ? {}
          : { mockBulkMessages: options.mockBulkMessages }),
      },
    },
    options.repository,
    shutdown.signal,
  );
  // Shared so a receipt, or a delete/reaction/edit/pin, that beats the send's
  // acknowledgement isn't lost.
  const receipts = new ReceiptBuffer();
  const pendingOps = new PendingOpsBuffer();
  const reactionWatch = new ReactionWatch();

  // Per-concern scopes (Settings → Diagnostics): send/sync/history errors
  // land under their own `ui:<scope>`, separate from the generic `app` one
  // `reportError`/`consoleReporter` use.
  const sendLog = createLogger('send');
  const syncLog = createLogger('sync');
  const historyLog = createLogger('history');
  const historyImportLog = createLogger('history-import');

  // Plugin errors outside start/stop (commands, transforms, hover actions…)
  // are logged under `plugins:<id>` and recorded on the plugin, so its card
  // shows them with Retry.
  let plugins: PluginRuntime | null = null;
  const registries = new Registries((error, owner, where) => {
    createLogger(`plugins:${owner}`).error(`failed in ${where}`, error);
    plugins?.reportRuntimeError(owner, error, where);
  });
  const commands = registries.commands;
  // Same scoping as spaces/local: per backend/account.
  const accountScope = (): string => {
    const connection = stores.settings.getState().connection;
    return scopeFor(registration.kind, connection.account ?? (connection.desktop.account || null));
  };
  // What the user deleted for themselves (kept encrypted with the rest of the
  // account's local data): the history archive still holds it and must not bring it back.
  const deleted = new DeletedMessages(storage, accountScope, () => clock.now());
  // Declared before `readState`, `send` and `sync`, which all use it; `sync`
  // attaches its queue and connection to it when built.
  // What signal-cli keeps of the attachments of a message that left for good is dropped.
  const attachmentCleanup = new AttachmentCleanup({
    backend,
    repository,
    onError: (error, context) => {
      syncLog.error(context, error);
    },
  });
  const releaseAttachments = (messages: readonly Message[]): void => {
    attachmentCleanup.release(messages);
  };
  const expiry = new ExpiryService({
    backend,
    repository,
    stores,
    clock,
    scheduler,
    deleted,
    releaseAttachments,
    onError: (error, context) => {
      syncLog.error(context, error);
    },
  });
  const directory = new ConversationDirectory({
    backend,
    repository,
    stores,
    clock,
    onError: (error, context) => {
      syncLog.error(context, error);
    },
  });
  const readState = new ReadStateService({
    backend,
    repository,
    stores,
    clock,
    scheduler,
    schedulePurge: (delayMs) => {
      expiry.schedulePurge(delayMs);
    },
  });
  const phonePrivacy = new PhonePrivacyService({
    backend,
    stores,
    scheduler,
    readState,
    onError: (error, context) => {
      syncLog.error(context, error);
    },
  });
  const profile = new ProfileService({
    backend,
    stores,
    onError: (error, context) => {
      syncLog.error(context, error);
    },
  });
  const userInput = trackUserInput(clock);
  cleanups.push(() => {
    userInput.stop();
  });
  const send = new SendService({
    sentMarkers: new SentMarkers(storage, accountScope),
    deleted,
    releaseAttachments,
    backend,
    repository,
    stores,
    clock,
    pipeline: registries,
    receipts,
    pendingOps,
    reactionWatch,
    readConversation: (id) => readState.markConversationRead(id),
    onExpiry: (at) => {
      expiry.noteExpiry(at);
    },
    onSent: (message) => {
      sync.replaySentReactions(message);
    },
    rememberPurged: (id) => {
      expiry.rememberPurged(id);
    },
    onIdentityBlocked: ({ conversationId, nonce, contactIds, startedAt }) => {
      identity.noteUntrusted(contactIds);
      // The dialog only for the chat on screen, and only if the user has not pressed a key or
      // a pointer button since the send went out (it would take focus from what they are doing);
      // otherwise the failed message's own "Review safety number" action is the way in.
      if (uiSelectors.selectedConversation(stores.ui.getState()) !== conversationId) return;
      if (userInput.since(startedAt)) return;
      stores.ui
        .getState()
        .openModal({ type: 'safetyNumberChange', props: { conversationId, nonce, contactIds } });
    },
    onError: (error, context) => {
      sendLog.error(context, error);
    },
  });
  // What follows every successful connect (steps are added below, once the
  // services they need exist). SyncService runs it, so a connect recovered by
  // Retry or its own timer is no different from the first one.
  const postConnect = new PostConnect((error, context) => {
    syncLog.error(context, error);
  });
  const snapshot = new AccountSnapshot(stores, storage, accountScope);
  // Only where a refused account can be linked again is there a use for it (and a place that keeps it encrypted).
  let cancelSnapshot: Cancel | undefined;
  const saveSnapshotSoon = (): void => {
    if (cancelSnapshot || !backend.canRelink()) return;
    cancelSnapshot = scheduler.setTimeout(() => {
      cancelSnapshot = undefined;
      if (!persistenceStopped) snapshot.save();
    }, SNAPSHOT_DELAY_MS);
  };
  cleanups.push(
    stores.contacts.subscribe(saveSnapshotSoon),
    stores.conversations.subscribe(saveSnapshotSoon),
    () => {
      cancelSnapshot?.();
    },
  );
  const sync = new SyncService({
    snapshot,
    backend,
    repository,
    stores,
    clock,
    scheduler,
    receipts,
    pendingOps,
    reactionWatch,
    readState,
    phonePrivacy,
    profile,
    expiry,
    deleted,
    releaseAttachments,
    directory,
    postConnect,
    onRequestAnswered: (e): Promise<void> => requests.applySynced(e),
    onVerificationSynced: (e): Promise<void> => identity.applySynced(e),
    onError: (error, context) => {
      syncLog.error(context, error);
    },
  });
  if (isTauri()) {
    cleanups.push(
      onDesktopMarkAllRead(() => {
        markAllRead(stores, (id) => sync.markConversationRead(id));
      }),
    );
  }
  const requests = new MessageRequestService({
    backend,
    repository,
    stores,
    sync,
    clock,
    releaseAttachments,
    deleted,
    onConversationDeleted: (id) => {
      send.forgetConversation(id);
      // Open when it went (the phone deleted it): the pane shows what it shows with nothing open.
      stores.ui.getState().deselectConversation(id);
    },
    onError: (error, context) => {
      syncLog.error(context, error);
    },
  });
  const groups = new GroupService({
    backend,
    repository,
    stores,
    clock,
    onError: (error, context) => {
      syncLog.error(context, error);
    },
  });
  const identity = new IdentityService({
    backend,
    repository,
    stores,
    clock,
    onError: (error, context) => {
      syncLog.error(context, error);
    },
  });
  const history = new HistoryService({
    backend,
    repository,
    stores,
    pendingOps,
    deleted,
    clock,
    purgePastDue: () => {
      expiry.schedulePurge(0);
    },
    onError: (error, context) => {
      historyLog.error(context, error);
    },
  });
  // The divider's marker is this visit's from the moment a chat is selected, before the list's first
  // render picks where to open (see HistoryService.snapshotUnreadMarker).
  cleanups.push(
    stores.ui.subscribe((s, prev) => {
      const selected = uiSelectors.selectedConversation(s);
      if (selected && selected !== uiSelectors.selectedConversation(prev))
        history.snapshotUnreadMarker(selected);
    }),
  );
  const historyImport = new HistoryImportService({
    backend,
    repository,
    stores,
    pendingOps,
    deleted,
    storage,
    onStoredChanged: async (id, placed) => {
      await sync.historyPlaced(id, placed);
      // Nothing more is coming for this chat: show it as it is now stored.
      if (placed.length === 0) await history.reload(id);
    },
    // Same scoping as spaces/local (app/dataScope.ts): per backend/account,
    // so switching accounts can never resume a different account's import.
    scope: accountScope,
    clock,
    scheduler,
    onError: (error, context) => {
      historyImportLog.error(context, error);
    },
  });

  const host = createPluginHost({
    stores,
    backend,
    send,
    sync,
    onError: (error, pluginId, where) => {
      createLogger(`plugins:${pluginId}`).error(`failed during ${where}`, error);
    },
  });
  const runtime = new PluginRuntime(host, registries, withUiPlugins(BUILTIN_PLUGINS), {
    safeMode: options.safeMode ?? false,
  });
  plugins = runtime;
  const notifications = new NotificationService({
    stores,
    clock,
    api:
      options.notificationApi ?? (isTauri() ? desktopNotificationApi() : browserNotificationApi()),
    source: sync,
    boost: (message) => registries.boostReason(message),
    isVisible: () => typeof document === 'undefined' || document.visibilityState === 'visible',
    focusWindow: () => {
      if (typeof window !== 'undefined') window.focus();
    },
    // Land on the conversation's message list by default (the "Focus the
    // message box when opening a conversation" setting puts it in the composer).
    onOpened: (id) => {
      if (typeof requestAnimationFrame !== 'undefined')
        requestAnimationFrame(() => {
          focusConversation(id, stores.settings.getState().behaviour.focusComposerOnOpen);
        });
    },
  });
  const keybinds = new KeybindDispatcher(
    commands,
    () => stores.settings.getState().keybinds,
    isMacPlatform(),
  );

  const storageAdmin = isTauri() ? desktopStorageAdmin() : null;
  registerCoreCommands(
    commands,
    stores,
    sync,
    signOutLabel(signOutFlowFor({ backend, storageAdmin })),
  );
  cleanups.push(...registerCoreStatusItems(registries, stores));

  // Appearance follows settings and plugin styles live.
  const doc = options.document;
  // In the desktop app, links open in the system browser, never in the window.
  if (doc && isTauri()) installDesktopLinks();
  if (doc) {
    const apply = (): void => {
      const s = stores.settings.getState();
      applyAppearance(doc, {
        ...s.appearance,
        customCss: options.safeMode ? '' : s.customCss,
        pluginCss: registries.combinedCss(),
        extraThemes: options.safeMode ? [] : s.customThemes.map(toTheme),
      });
    };
    apply();
    cleanups.push(
      stores.settings.subscribe((s, prev) => {
        if (
          s.appearance !== prev.appearance ||
          s.customCss !== prev.customCss ||
          s.customThemes !== prev.customThemes
        )
          apply();
      }),
      registries.styles.subscribe(apply),
    );
    // Freeze diagnostics: watches for a stalled main thread. Only with a
    // real `document` — never in headless tests — covering desktop and
    // browser alike.
    cleanups.push(installStallDetector(stores));
  }

  // Set by `dispose()`: late post-connect steps undo what they attach instead of leaking it.
  let disposed = false;
  postConnect.add('before-live', 'notifications', () => {
    notifications.start();
  });
  postConnect.add('after-ready', 'history import', () => {
    // Fire-and-forget: it waits on the session store (ready, not
    // catchingUp) and runs in the background for as long as it takes;
    // nothing here should block on it.
    void historyImport.start();
  });
  postConnect.add('after-ready', 'outbox restore', async () => {
    await send.restoreOutbox();
  });
  postConnect.add('after-ready', 'attachment cleanup retry', () => {
    attachmentCleanup.retry();
  });
  postConnect.add('after-ready', 'message request deletes', async () => {
    await requests.finishDeletes();
  });
  postConnect.add('after-ready', 'backend registration', async () => {
    // sync.start() connected, so the adapter has loaded.
    const loaded = await ready;
    registration.onStarted?.(loaded, { stores });
  });
  postConnect.add('after-ready', 'plugins', async () => {
    await runtime.startAll();
  });
  postConnect.add('after-ready', 'backend attach', async () => {
    const loaded = await ready;
    if (!registration.attach) return;
    const detach = registration.attach(loaded, { stores });
    // dispose() may have run while this waited: its cleanups are gone, so undo it now.
    if (disposed) detach();
    else cleanups.push(detach);
  });
  let started = false;
  const admin: AppAdmin = {
    probeDaemon: async (url, signal) => {
      const { probeDaemon } = await import('@/core/backend/signal-cli');
      return probeDaemon(url, {
        ...(options.fetch ? { fetch: options.fetch } : {}),
        ...(signal ? { signal } : {}),
      });
    },
    exportHistory: (onProgress) => exportHistory(repository, stores, new Date(), onProgress),
    clearHistory: async () => {
      await repository.clear();
      // The archive is still on signal-cli; clearing our copy re-allows a
      // full import instead of leaving it stuck at "done" against an empty
      // repository.
      historyImport.reset();
    },
    sentOriginalsUsage: (scope) => repository.sentOriginalsUsage(scope),
    dropSentOriginals: async (scope) => {
      const dropped = await repository.dropSentOriginals(scope);
      if (dropped.attachmentIds.length === 0) return dropped;
      // Messages already loaded still carry the flag: clear it there too.
      const gone = new Set(dropped.attachmentIds);
      const messages = stores.messages.getState();
      for (const window of Object.values(messages.windows)) {
        for (const message of Object.values(window.byId)) {
          if (!message.attachments.some((a) => a.original === true && gone.has(a.id))) continue;
          messages.update(message.conversationId, message.id, (m) => ({
            ...m,
            attachments: m.attachments.map((a) => {
              if (a.original !== true || !gone.has(a.id)) return a;
              const { original: _original, ...rest } = a;
              return rest;
            }),
          }));
        }
      }
      return dropped;
    },
    disconnect: () => sync.stop(),
    clearAccountData: async () => {
      // Stops the local-state binding first (flushing what it holds, which
      // the removal below then deletes) so nothing re-creates it, and keeps
      // a later account discovery from binding a fresh one. Settings and
      // spaces keep persisting: signing out keeps them (README).
      persistenceStopped = true;
      scoped.dispose('local');
      for (const key of accountDataKeys(
        storage.keys?.() ?? [],
        registration.kind,
        accountOfScope(currentScope),
      )) {
        storage.removeItem(key);
      }
      if (hasPendingWrites(storage)) await storage.flush();
    },
    resumePersistence: () => {
      if (!persistenceStopped || persistenceEnded) return;
      persistenceStopped = false;
      // Its state is still in memory; what changes from here on is written again.
      scoped.replace('local', bindLocal);
    },
    setPendingHistoryClear: async (pending) => {
      if (pending) storage.setItem(PENDING_HISTORY_CLEAR_KEY, '1');
      else storage.removeItem(PENDING_HISTORY_CLEAR_KEY);
      if (hasPendingWrites(storage)) await storage.flush();
    },
    flush: () => {
      flushBindings();
      void configSync?.flush();
    },
    persist: async () => {
      flushBindingsStrictly();
      await configSync?.flush();
      // An encrypted (hydrated) store writes through asynchronously; moving
      // on before it finishes would lose exactly the change that needed it.
      if (hasPendingWrites(storage)) await storage.flush();
    },
    reload: async (search) => {
      await admin.persist();
      if (search === undefined) window.location.reload();
      else window.location.search = search;
    },
    stopPersistence: () => {
      // Flushes each binding, then unsubscribes it: nothing writes to
      // storage again after this (Settings → Privacy & security, Erase —
      // docs/agents/ENCRYPTION.md, "Erase" — must not let a later debounced write
      // or pagehide flush re-create what was just cleared). Also stops a
      // later `rebindToAccount` from creating a fresh binding.
      persistenceStopped = true;
      persistenceEnded = true;
      disposeBindings();
      // Nor to the config folder, which erase is about to delete.
      configSync?.dispose();
    },
    syncContactsAndGroups: async () => {
      // Backends without an equivalent (the mock) lack the `contactSync`
      // feature, and this does nothing for them. The resulting contacts/groups land through the
      // adapter's own conversationUpdated/contactUpdated events, which
      // SyncService already turns into store updates — nothing further to
      // do here.
      if (backend.capabilities.features.has('contactSync')) await backend.syncContactsAndGroups();
    },
  };

  return {
    stores,
    backend,
    repository,
    backends,
    registries,
    commands,
    keybinds,
    plugins: runtime,
    sync,
    readState,
    phonePrivacy,
    profile,
    expiry,
    send,
    requests,
    groups,
    identity,
    history,
    historyImport,
    backendReady: ready,
    safeMode: options.safeMode ?? false,
    notifications,
    readClipboardFiles: isTauri() ? desktopClipboardFiles : null,
    linkPreviewFetch: isTauri() ? desktopLinkPreviewFetch : (options.linkPreviewFetch ?? null),
    admin,
    desktop: isTauri() ? desktopAdmin() : null,
    storageAdmin,
    logs,

    async start() {
      if (started) return;
      // Sign-out (signOutFlow.ts) sets this when its own `clearHistory()`
      // failed after the vault was already signed out of: honour it now,
      // before connecting, so the previous account's cache is never shown
      // under whatever runs next. Left set (and retried next boot) if this
      // attempt fails too, rather than blocking boot on it.
      if (storage.getItem(PENDING_HISTORY_CLEAR_KEY) !== null) {
        try {
          await admin.clearHistory();
          await admin.setPendingHistoryClear(false);
        } catch (error) {
          reportError(error, 'retrying a pending history clear from sign-out');
        }
      }
      // A failure (e.g. signal-cli has no account yet) leaves `started` false so
      // a retry runs this again. Once connected, SyncService has also run the
      // post-connect steps (see `postConnect`), whichever path got it there.
      await sync.start();
      // Boot waits for the steps (Retry, which calls `sync.start()`, doesn't).
      await sync.settled();
      started = true;
    },

    async relinked() {
      await sync.stop();
      await sync.start();
      await sync.settled();
      started = true;
    },

    flush() {
      flushBindings();
      void configSync?.flush();
    },

    flushConfig() {
      return configSync?.flush() ?? Promise.resolve();
    },

    async abortInFlight() {
      shutdown.abort();
      let cancel: Cancel | undefined;
      const gaveUp = new Promise<void>((resolve) => {
        cancel = scheduler.setTimeout(resolve, ABORT_SETTLE_MS);
      });
      await Promise.race([send.settled(), gaveUp]);
      cancel?.();
    },

    async dispose() {
      disposed = true;
      shutdown.abort();
      // Every step runs even if an earlier one throws, and the backend is always disconnected.
      const step = async (what: string, run: () => void | Promise<void>): Promise<void> => {
        try {
          await run();
        } catch (error) {
          reportError(error, `dispose: ${what} failed`);
        }
      };
      for (const off of cleanups.splice(0)) await step('a cleanup', off);
      persistenceStopped = true;
      persistenceEnded = true;
      await step('persistence bindings', disposeBindings);
      await step('notifications', () => {
        notifications.stop();
      });
      await step('plugins', () => runtime.stopAll());
      await step('history import', () => historyImport.stop());
      await step('sync', () => sync.stop());
    },
  };
}

/**
 * With the config tier in use, `storage` holds only the private settings (the connection and each
 * plugin's own settings), under the same key and in the same envelope, so older code that reads it
 * still parses it (the config keys are simply missing and take their defaults).
 */
const privateSettingsSchema: VersionedSchema<PrivateSettingsData> = {
  key: baseSettingsSchema.key,
  version: baseSettingsSchema.version,
  defaults: () => selectPrivateSettingsData(defaultSettings()),
  parse: (data) => selectPrivateSettingsData(parseSettings(data)),
};

function bindPrivateSettings(
  store: Subscribable<SettingsState>,
  storage: KeyValueStorage,
  onError: (error: unknown) => void,
): PersistenceBinding {
  // `bindPersistence` writes when the selected value's identity changes: a plugin switched on or
  // off (which is not private) rebuilds the selection but must not write, so an unchanged one
  // keeps its identity.
  let last = selectPrivateSettingsData(store.getState());
  let lastJson = JSON.stringify(last);
  const select = (state: SettingsState): PrivateSettingsData => {
    const next = selectPrivateSettingsData(state);
    const json = JSON.stringify(next);
    if (json === lastJson) return last;
    last = next;
    lastJson = json;
    return next;
  };
  return bindPersistence(store, storage, privateSettingsSchema, select, undefined, onError);
}

/** The registration for the stored choice; the default before the user has chosen. */
function pickBackend(backends: BackendRegistry, chosen: string | null): BackendRegistration {
  const registration = backends.get(chosen ?? DEFAULT_BACKEND) ?? backends.list()[0];
  if (!registration) throw new Error('No backend is registered');
  return registration;
}

/** The encrypted desktop storage, which reports the writes it could not make. */
function isHydrated(storage: KeyValueStorage): storage is HydratedKeyValue {
  return typeof (storage as { onWriteError?: unknown }).onWriteError === 'function';
}

/** A storage whose writes complete asynchronously (`HydratedKeyValue`). */
function hasPendingWrites(
  storage: KeyValueStorage,
): storage is KeyValueStorage & { flush(): Promise<void> } {
  return typeof (storage as { flush?: unknown }).flush === 'function';
}
