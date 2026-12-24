/**
 * The composed app as the React tree sees it. Declared here (not in app/) so
 * features can depend on it without importing the composition root; the
 * concrete `Snowdrop` from app/createSnowdrop satisfies this structurally.
 */
import { createContext, use, type ReactNode } from 'react';
import type {
  BackendOption,
  ChatBackend,
  DesktopAdmin,
  OutgoingLinkPreview,
  StorageAdmin,
} from '@/core/backend';
import type { CommandRegistry, KeybindDispatcher } from '@/core/commands';
import type { LogAdmin } from '@/core/lib';
import type {
  MessageRepository,
  SentOriginalsDropped,
  SentOriginalsScope,
  SentOriginalsUsage,
} from '@/core/persistence';
import type { PluginRuntime, Registries } from '@/core/plugins';
import type {
  HistoryExport,
  HistoryImportService,
  HistoryService,
  NotificationService,
  GroupService,
  IdentityService,
  MessageRequestService,
  SendService,
  SyncService,
} from '@/core/services';
import type { Stores } from '@/core/stores';

/** Result of Settings → Connection → Test connection. */
export type DaemonProbe =
  { ok: true; accounts: number | null } | { ok: false; kind: string; message: string };

/** App-level maintenance the settings and onboarding screens need. */
export interface AppAdmin {
  /** Checks a signal-cli daemon URL (GET /api/v1/check, then listAccounts). */
  probeDaemon(url: string, signal?: AbortSignal): Promise<DaemonProbe>;
  /** Everything stored locally, as JSON-serialisable data. */
  exportHistory(onProgress?: (done: number, total: number) => void): Promise<HistoryExport>;
  /** Deletes all stored messages and outbox entries (settings are kept). */
  clearHistory(): Promise<void>;
  /**
   * The space the full-quality copies of your sent photos take (see
   * `MessageRepository.sentOriginalsUsage`): everything without a scope, or
   * only messages sent before `scope.olderThan`.
   */
  sentOriginalsUsage(scope?: SentOriginalsScope): Promise<SentOriginalsUsage>;
  /**
   * Removes the full-quality copies of photos sent before `scope.olderThan`.
   * Their messages show at preview quality from then on, including the ones
   * already on screen.
   */
  dropSentOriginals(scope: SentOriginalsScope): Promise<SentOriginalsDropped>;
  /**
   * Stops syncing and disconnects the backend, so nothing from the current
   * account can land in storage after a following `clearHistory()`. Only
   * for flows that reload or restart right after (account switch, sign-out).
   */
  disconnect(): Promise<void>;
  /**
   * Sign-out: deletes the signed-out account's local data (contact notes,
   * pins, mutes, drafts, message-request decisions, recent stickers, the
   * peers list and resume cursors). Settings, themes and spaces are kept.
   * Call after `disconnect()`, then restart: it stops local-state
   * persistence so nothing is written back. For the demo it deletes the
   * demo's local state (drafts, pins, notes), before the reload that leaves it.
   */
  clearAccountData(): Promise<void>;
  /**
   * Undoes `clearAccountData()`'s stop of local-state persistence, for a flow that failed after it
   * and leaves the user in the running session: what they do from here on is saved again.
   */
  resumePersistence(): void;
  /**
   * Marks (or clears) a flag the next boot honours by clearing history
   * before starting. Set when `clearHistory()` fails partway through
   * sign-out (the vault is already signed out and the next boot unlocks
   * with the same key, so the old account's cache must still go) — cleared
   * once a later `clearHistory()` actually succeeds. Awaiting it guarantees
   * the flag itself reaches storage, even if the process restarts right after.
   */
  setPendingHistoryClear(pending: boolean): Promise<void>;
  /** Writes debounced persisted state now (before a reload). */
  flush(): void;
  /**
   * Flushes and waits until persisted state has actually reached storage
   * (encrypted writes finish asynchronously) — without reloading. Rejects when storage
   * refuses a write (full, blocked), so the caller can stay put instead of losing the change. Use this
   * when something after the flush (e.g. `storageAdmin.signOut()`) must not
   * start until settings have actually landed.
   */
  persist(): Promise<void>;
  /**
   * `persist()`, then reloads — optionally with a new query string. Use
   * this instead of `location.reload()`.
   */
  reload(search?: string): Promise<void>;
  /** Flushes, then unsubscribes every persistence binding (Settings → Privacy & security, Erase). */
  stopPersistence(): void;
  /**
   * Settings → Connection → "Sync contacts and groups": asks the primary
   * device to resend contacts/groups/the block list, when the backend
   * supports it (signal-cli only). A no-op otherwise, so the caller never
   * needs to check which backend is running.
   */
  syncContactsAndGroups(): Promise<void>;
}

export interface AppServices {
  stores: Stores;
  registries: Registries;
  commands: CommandRegistry;
  keybinds: KeybindDispatcher;
  plugins: PluginRuntime;
  sync: SyncService;
  send: SendService;
  requests: MessageRequestService;
  groups: GroupService;
  identity: IdentityService;
  history: HistoryService;
  /**
   * Progress lives in `stores.session.getState().historyImport`; this is
   * only the action Settings' "failed — Retry" needs.
   */
  historyImport: Pick<HistoryImportService, 'retry'>;
  /**
   * The only transport capabilities the UI may touch directly: its kind,
   * lazy attachment URLs (render-only, see ChatBackend.resolveAttachmentUrl,
   * plus the retain/release pair `useAttachmentUrl` uses to keep an
   * on-screen one from being evicted), the same pair for stickers
   * (`useStickerUrl`), people's and groups' pictures (`useAvatarSrc`), the sticker picker's pack list, the new-message
   * dialog's read-only recipient lookup, and attachment backfill (`useAttachmentUrl` — the
   * actual outcome still arrives through the sync engine as a
   * `session.attachmentBackfills` update, not read back from here).
   * Everything else goes through the services.
   */
  backend: Pick<
    ChatBackend,
    | 'kind'
    | 'resolveAttachmentUrl'
    | 'readAttachmentBlob'
    | 'retainAttachmentUrl'
    | 'releaseAttachmentUrl'
    | 'resolveAvatarUrl'
    | 'peekAvatarUrl'
    | 'resolveStickerUrl'
    | 'retainStickerUrl'
    | 'releaseStickerUrl'
    | 'listStickerPacks'
    | 'getStickerPack'
    | 'installStickerPack'
    | 'link'
    | 'canRelink'
    | 'capabilities'
    | 'requestAttachmentBackfill'
    | 'lookupRecipient'
  >;
  /** The registered transports (Settings → Connection lists them). */
  backends: { options(): readonly BackendOption[] };
  /** Desktop notification permission + a test notification. */
  notifications: Pick<
    NotificationService,
    'permission' | 'requestPermission' | 'test' | 'onPermissionChange'
  >;
  /** Native file/image clipboard fallback, available only in the desktop shell. */
  readClipboardFiles: (() => Promise<File[]>) | null;
  /**
   * Settings → Behaviour → "Link previews": fetches a URL's preview
   * metadata from this device. Desktop only (null in the browser build,
   * which has no backend for it); resolves to `undefined` for "no preview".
   */
  linkPreviewFetch:
    ((url: string, signal?: AbortSignal) => Promise<OutgoingLinkPreview | undefined>) | null;
  admin: AppAdmin;
  /** The desktop app's signal-cli management (Settings → Connection, About); null in the browser. */
  desktop: DesktopAdmin | null;
  /** Encrypted storage (Settings → Privacy & security, docs/agents/ENCRYPTION.md); null in the browser. */
  storageAdmin: StorageAdmin | null;
  /** Settings → Data & storage → Diagnostics (the on-disk log + verbose floor); null in the browser. */
  logs: LogAdmin | null;
  /** Started in safe mode: imported themes and Custom CSS are not applied and no plugin runs. */
  readonly safeMode: boolean;
  /** Read-only history queries (search, media gallery, mentions inbox, pins). */
  repository: Pick<
    MessageRepository,
    'search' | 'media' | 'mentions' | 'pinned' | 'readSentMedia' | 'readEmojiImage' | 'get' | 'page'
  >;
  /** Connects and syncs; the app calls it once a backend has been chosen. */
  start(): Promise<void>;
}

const SnowdropContext = createContext<AppServices | null>(null);

export function SnowdropContextProvider({
  value,
  children,
}: {
  value: AppServices;
  children: ReactNode;
}) {
  return <SnowdropContext value={value}>{children}</SnowdropContext>;
}

export function useSnowdrop(): AppServices {
  const snowdrop = use(SnowdropContext);
  if (!snowdrop) throw new Error('useSnowdrop must be used inside <SnowdropProvider>');
  return snowdrop;
}

/** The services when there is a provider, else null (primitives that also render on their own). */
export function useOptionalSnowdrop(): AppServices | null {
  return use(SnowdropContext);
}

export function useStores(): Stores {
  return useSnowdrop().stores;
}
