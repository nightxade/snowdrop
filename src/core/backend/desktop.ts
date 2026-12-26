/**
 * The desktop app's signal-cli management, as the UI sees it (onboarding,
 * Settings → Connection, About). Implemented by src/platform/tauri; null in
 * the browser.
 */

/**
 * How the desktop app reaches signal-cli. By default it runs signal-cli as a
 * child process (`signal-cli jsonRpc`) — downloaded into the app's own data
 * directory the first time it's needed, or a build-time bundled sidecar in a
 * `tauri:build:bundled` build; an external HTTP daemon on this computer is
 * the advanced alternative.
 */
export interface DesktopConnection {
  mode: 'spawn' | 'external';
  /** Spawn: absolute path of a signal-cli you installed ('' = auto: downloaded, then bundled, then PATH). */
  binaryPath: string;
  /** Spawn: run signal-cli for this account only (`-a`); '' = multi-account. */
  account: string;
  /** External: the daemon's address (loopback only). */
  externalUrl: string;
}

/**
 * Every `kind` the desktop commands can fail with: the serialized names of Rust's
 * `ErrorKind` (src-tauri/src/error.rs), kept equal by a test.
 */
export const DESKTOP_ERROR_KINDS = [
  'unreachable',
  'timeout',
  'not-installed',
  'config',
  'invalid-response',
  'cancelled',
  /** A request stopped by its caller (`signal_cli_cancel`) before it was answered. */
  'aborted',
  'keyring-unavailable',
  'keyring-locked',
  'keyring-corrupt',
  'keyring-secret-missing',
  'auth-failed',
  'slot-missing',
  /**
   * Removing a recovery or passphrase slot would leave no way to ever
   * unlock Snowdrop again. The UI should explain that another method needs
   * setting up first, not just show a generic failure.
   */
  'last-unlock-method',
  'keys-file-corrupt',
  'recovery-code-typo',
  'vault-corrupt',
  'vault-blob-corrupt',
  'no-ram-dir',
  'already-running',
  /**
   * `signal_cli_connect` while storage is `'locked'` or `'needsSetup'`: the
   * signal-cli vault can't be restored or created yet. The UI should route
   * to the unlock or setup screen rather than retry.
   */
  'storage-locked',
  'internal',
] as const;

export type DesktopErrorKind = (typeof DESKTOP_ERROR_KINDS)[number];

export interface ResolvedProgram {
  path: string;
  /**
   * Where it came from: the history-enabled build installed by `scripts/
   * build-signal-cli.sh --install`, as a native executable (`patchedNative`,
   * preferred) or as the Java build (`patched`, also what runs when the
   * native one can't), downloaded by Snowdrop, bundled with the app, the
   * configured path, or PATH.
   */
  source: 'patchedNative' | 'patched' | 'downloaded' | 'bundled' | 'configured' | 'path';
}

export type DesktopProbeResult =
  | { ok: true; accounts: number | null; version: string | null; program: ResolvedProgram | null }
  | { ok: false; kind: DesktopErrorKind; message: string };

export type LocateResult =
  ({ ok: true } & ResolvedProgram) | { ok: false; kind: DesktopErrorKind; message: string };

export interface DesktopInfo {
  /**
   * The signal-cli version Snowdrop manages here — downloaded on first
   * launch, or (only in a `tauri:build:bundled` build) shipped with the app.
   * Null when nothing's installed yet, or Settings → Connection points at a
   * signal-cli the user supplied themselves.
   */
  managedSignalCli: string | null;
  /** Its upstream release page, when `managedSignalCli` is set. */
  signalCliReleaseUrl: string | null;
  /** Only set in a bundled build: its licence text (GPL-3.0). */
  signalCliLicense: string | null;
  /** Only set in a bundled build: where its exact source is. */
  signalCliSource: string | null;
  /** signal-cli's data directory (the linked account lives here). */
  dataDir: string;
  logFile: string | null;
  /**
   * Whether a system tray icon exists at all on this host
   * (src-tauri/src/tray.rs) — false on Linux with no AppIndicator/
   * StatusNotifierItem host (plain GNOME without the extension, a minimal
   * WM, most containers), or if building the tray icon failed for some
   * other reason. Settings → Behaviour hides "Keep running in the tray"
   * when this is false.
   */
  trayAvailable: boolean;
}

/** The signal-cli release this build downloads, for the host it's running on. */
export interface PinnedRelease {
  version: string;
  repo: string;
  assetName: string;
  /** Approximate compressed download size, for the first-run screen's copy. */
  downloadSizeBytes: number | null;
}

export interface InstallStatus {
  installed: boolean;
  version: string | null;
  path: string | null;
}

export interface InstallProgress {
  received: number;
  /** Null until the response declares a Content-Length. */
  total: number | null;
}

/**
 * Whether the OS keyring can hold Snowdrop's keyring slot secret
 * (src-tauri/src/secrets.rs). Never carries the secret itself.
 */
export interface KeyringStatus {
  /** Whether a keyring answered at all (a locked one still counts). */
  available: boolean;
  /** Whether it already holds a slot secret. */
  hasSecret: boolean;
  backend: 'secret-service' | 'macos-keychain' | 'windows';
}

export type InstallResult =
  { ok: true; status: InstallStatus } | { ok: false; kind: DesktopErrorKind; message: string };

/** `storage_setup`'s `mode` (src-tauri/src/storage.rs). */
export type StorageSetupMode = 'keyring' | 'passphrase';

/** `storage_unlock`'s `method` (src-tauri/src/storage.rs). */
export type StorageUnlockMethod = 'recovery' | 'passphrase';

/** Why storage is `'locked'` or `'unavailable'` (`StorageStatus.reason`). */
export type StorageReason =
  | 'keyringUnavailable'
  | 'keyringLocked'
  | 'keyringSecretMissing'
  | 'passphraseRequired'
  | 'noRamDir'
  | 'alreadyRunning';

/**
 * The storage state machine's status (src-tauri/src/storage.rs), the one
 * shape every `storage_*` command returns so the UI always re-renders from a
 * single source of truth (docs/agents/ENCRYPTION.md).
 */
export interface StorageStatus {
  state: 'needsSetup' | 'locked' | 'unlocked' | 'unavailable';
  /** Only present for `'locked'`/`'unavailable'`. */
  reason: StorageReason | null;
  hasRecovery: boolean;
  hasPassphrase: boolean;
  hasKeyring: boolean;
  keyringBackend: 'secret-service' | 'macos-keychain' | 'windows';
  /** An unencrypted `signal-cli/` dir from before the vault existed. */
  legacyPlaintext: boolean;
  /** `SNOWDROP_SIGNAL_CLI_DATA`, or an external daemon, is in use. */
  vaultDisabled: boolean;
  /**
   * `true` once "Erase all local data" has run in this process: `state` is
   * `'needsSetup'`, but every other storage command refuses until the app
   * restarts (docs/agents/ENCRYPTION.md, "Erase").
   */
  restartRequired: boolean;
}

/**
 * `storage_create_recovery`'s reply: the plaintext code, shown once. The key is only staged (in
 * memory, never written) until `confirmRecovery`; `status` still shows the stored state.
 */
export interface CreateRecoveryResult {
  code: string;
  status: StorageStatus;
}

/** What `storage_erase_all` and `storage_sign_out` answer: best-effort, so failures are reported, not thrown. */
export interface EraseResult {
  status: StorageStatus;
  failures: string[];
}

/**
 * Encrypted storage, as the bootstrap gate and the setup/unlock screens see
 * it (docs/agents/ENCRYPTION.md, "UX"). Implemented by `src/platform/tauri`; the
 * gate (`src/app/StorageGate.tsx`) is the only thing that calls it directly.
 */
export interface StorageAdmin {
  status(): Promise<StorageStatus>;
  /** Whether the OS keyring is usable right now, for the setup screen's default. */
  keyringStatus(): Promise<KeyringStatus>;
  setup(mode: StorageSetupMode, passphrase: string | null): Promise<StorageStatus>;
  unlock(method: StorageUnlockMethod, secret: string, remember: boolean): Promise<StorageStatus>;
  /**
   * Makes a recovery key and returns the plaintext code, shown once. Never log it. Nothing is
   * written yet (a key already in place stays valid): `confirmRecovery` commits it once the user
   * has saved the code, and a staged key that is never confirmed is dropped.
   */
  createRecovery(): Promise<CreateRecoveryResult>;
  /** The user saved the code `createRecovery` returned: writes it, replacing any earlier key. */
  confirmRecovery(): Promise<StorageStatus>;
  /** Removes the recovery slot, if any (Settings → Privacy & security). */
  removeRecovery(): Promise<StorageStatus>;
  /** `null` removes the passphrase slot; a string adds or replaces it. */
  setPassphrase(passphrase: string | null): Promise<StorageStatus>;
  /** Re-enrols a keyring slot for the current provider (e.g. after switching keyrings). */
  enrollKeyring(): Promise<StorageStatus>;
  /** Base64 of the 32-byte web cache key; only resolves while unlocked. */
  webcacheKey(): Promise<string>;
  /**
   * Encrypts a history export under a passphrase the user typed, in Rust
   * (docs/agents/ENCRYPTION.md, "Encrypted history export"). Resolves with the
   * file's bytes as base64. Never log either argument.
   */
  encryptExport(passphrase: string, plaintext: string): Promise<string>;
  eraseAll(): Promise<EraseResult>;
  /**
   * Signs out of Signal on this computer (docs/agents/ENCRYPTION.md, "Sign out"):
   * removes this computer's signal-cli vault (keys, sessions, contacts and
   * message history), but keeps `keys.json`, the keyring entry and every
   * Snowdrop setting — storage stays set up, so a restart finds it already
   * unlocked. Only resolves while `signal-cli` and unlocked; the caller
   * must flush its own settings first (they're kept) and restart
   * afterwards (the vault bridge is one-shot per process, same as `eraseAll`).
   */
  signOut(): Promise<EraseResult>;
  /**
   * Restarts the whole app process. Only needed after `eraseAll`: the vault
   * bridge and the single-instance lock are one-shot per process
   * (docs/agents/ENCRYPTION.md, "Erase").
   */
  restart(): Promise<void>;
}

export interface DesktopAdmin {
  /** Checks a configuration without disturbing the running signal-cli. */
  probe(desktop: DesktopConnection): Promise<DesktopProbeResult>;
  /** Which signal-cli program a configuration would run. */
  locate(desktop: Pick<DesktopConnection, 'binaryPath'>): Promise<LocateResult>;
  info(): Promise<DesktopInfo>;
  /** The release this build would download for this host. */
  pinnedRelease(): Promise<PinnedRelease>;
  /** Whether the pinned signal-cli is already downloaded. */
  installStatus(): Promise<InstallStatus>;
  /**
   * Downloads and installs the pinned signal-cli release, calling
   * `onProgress` as bytes arrive. Resolves once installed, or with the
   * reason it couldn't (no network, a checksum mismatch, disk, or that
   * `cancelInstall` was called).
   */
  install(onProgress: (progress: InstallProgress) => void): Promise<InstallResult>;
  /** Cancels a download/install in progress, if any. */
  cancelInstall(): Promise<void>;
}
