//! The storage state machine (docs/agents/ENCRYPTION.md, "Implementation plan",
//! step 4): `NeedsSetup → Locked → Unlocked`, plus `Unavailable` when
//! nothing can proceed at all (no RAM dir, or another instance already
//! running). The steps that also need the service are in `control.rs`;
//! this module is plain logic, testable with `secrets::FakeStore` and an
//! injected runtime-dir resolver, same as `keyslots` and `vault`.
//!
//! What this module does *not* do: wire a [`vault::VaultSession`] into the
//! signal-cli process (spawn dir, sync triggers, media) — that's task 4b,
//! via [`StorageService::vault_session_parts`].

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::aead::Key32;
use crate::error::{Error, ErrorKind};
use crate::keyslots::{self, RecoveryCode};
use crate::secrets::{self, KeyringSlot, KeyringStore, SecretStore};
use crate::vault::{InstanceLock, Vault};

/// Resolves the RAM-backed signal-cli runtime dir (`vault::resolve_runtime_dir`
/// in production; a temp-dir closure in tests).
pub type RuntimeDirResolver = Box<dyn Fn() -> Result<PathBuf, Error> + Send + Sync>;

/// A hook run (synchronously), with no lock held on this service, between
/// [`StorageService::begin_erase`]/[`begin_sign_out`](StorageService::begin_sign_out)
/// and their `finish_*` counterparts, before anything is deleted. Task 4b
/// hangs the signal-cli shutdown and vault discard off this, since storage
/// itself knows nothing about the running process. `Arc`, not `Box`: the
/// caller clones the list out of `on_erase` under a brief lock (see
/// [`StorageService::begin_erase`]) and runs it afterwards with that lock
/// released — the whole point being that nothing here can still be holding
/// storage's own lock while a hook reaches back into `Service`, which takes
/// its own lock to stop the backend, while `Service::connect` holds that
/// same lock across a call back into storage (docs/agents/ENCRYPTION.md, "Erase";
/// this is the deadlock `begin_erase`/`finish_erase` avoid).
pub type EraseHook = Arc<dyn Fn() + Send + Sync>;

/// Where `keys.json` and the vault live, plus `snowdrop.log` (deleted,
/// along with its `.1` rotation, by both [`StorageService::erase_all`] and
/// sign-out: an erase or a sign-out that leaves the old log behind would
/// leave this account's history sitting in plaintext next to a vault that's
/// otherwise gone). All under the app data dir.
#[derive(Debug, Clone)]
pub struct StoragePaths {
    pub app_data_dir: PathBuf,
    pub keys_path: PathBuf,
    pub vault_dir: PathBuf,
    pub log_file: Option<PathBuf>,
    /// Whether the data override (`app_id.rs`) pointed signal-cli somewhere
    /// outside Snowdrop's management when the app started (`AppDirs`'s
    /// `signal_cli_data_dir`) — that data is never Snowdrop's to encrypt or
    /// migrate (docs/agents/ENCRYPTION.md, "Not covered"). Read once at startup and
    /// carried in here, the same way `vault::runtime::resolve_with` takes
    /// its environment lookup as a parameter rather than reading it live:
    /// the real value can never change during a run, and a live read would
    /// only invite a race against whatever else in the process touches
    /// process-wide environment state (e.g. two tests running in parallel).
    pub external_override: bool,
    /// Snowdrop's plain config folder (`configdir.rs`, `$XDG_CONFIG_HOME/snowdrop`). Erase
    /// deletes it (a symlink is unlinked, never followed); sign-out keeps it.
    pub config_dir: Option<PathBuf>,
    /// The app's own databases, sealed with the web cache key. Erase deletes them, and so does
    /// setting up: what an earlier key left is unreadable for good. Sign-out keeps them.
    pub databases: Vec<PathBuf>,
}

impl StoragePaths {
    pub fn new(app_data_dir: PathBuf, log_file: Option<PathBuf>, external_override: bool) -> Self {
        Self {
            keys_path: app_data_dir.join("keys.json"),
            vault_dir: app_data_dir.join("vault"),
            app_data_dir,
            log_file,
            external_override,
            config_dir: None,
            databases: Vec::new(),
        }
    }

    pub fn with_databases(mut self, databases: Vec<PathBuf>) -> Self {
        self.databases = databases;
        self
    }

    pub fn with_config_dir(mut self, config_dir: PathBuf) -> Self {
        self.config_dir = Some(config_dir);
        self
    }
}

/// An existing plaintext `<app data>/signal-cli/` left by a build that
/// predates the vault (docs/agents/ENCRYPTION.md, "Migration").
fn legacy_signal_cli_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("signal-cli")
}

/// `<app data>/bin/`: where `signal_cli_install.rs` installs a downloaded
/// signal-cli (and stages one mid-download) — removed by
/// [`StorageService::finish_erase`], but never by sign-out: erasing wipes
/// everything Snowdrop manages here, while signing out only ends an account
/// session and must leave the installed binary alone so the next sign-in
/// doesn't have to re-download ~123 MB.
fn bin_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("bin")
}

/// Whether `<app data>/signal-cli/` looks like signal-cli's own plaintext
/// *data* dir, left by a build that predates the vault
/// (docs/agents/ENCRYPTION.md, "Migration") — not just any directory happening to
/// exist at that path. signal-cli's own layout is exactly `data/`,
/// `attachments/`, `avatars/`, `stickers/` (`PathConfig.createDefault`
/// upstream), so this requires a `data/` *subdirectory* specifically.
///
/// This distinction used to matter a lot: before `signal_cli_install.rs`
/// moved its installs under `<app data>/bin/`, a downloaded-but-never-yet-
/// run signal-cli binary lived at this exact same path
/// (`<app data>/signal-cli/<version>/signal-cli`) and had no `data/`
/// subdirectory at all — but the old, cruder check (any directory at all)
/// still treated it as legacy data, synced the ~370 MB binary into the
/// vault, garbage-collected the real account data's blobs out from under
/// it, and then deleted the "legacy dir" — taking the binary with it.
fn is_legacy_signal_cli_dir(app_data_dir: &Path) -> bool {
    legacy_signal_cli_dir(app_data_dir).join("data").is_dir()
}

/// Why storage is [`StorageState::Locked`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockedReason {
    /// No keyring service answered at all.
    KeyringUnavailable,
    /// The keyring is reachable but locked or refused access.
    KeyringLocked,
    /// The file has a keyring slot, but the OS keyring has no secret (or one
    /// that doesn't unwrap it) for it — corrupt and auth-failed collapse
    /// into this too; the unlock screen's remedy is the same either way: a
    /// recovery code, a passphrase, or re-enrolling once unlocked.
    KeyringSecretMissing,
    /// No keyring slot at all: passphrase mode, or recovery-only. The user
    /// must type something manually every launch.
    PassphraseRequired,
}

impl LockedReason {
    fn as_str(self) -> &'static str {
        match self {
            Self::KeyringUnavailable => "keyringUnavailable",
            Self::KeyringLocked => "keyringLocked",
            Self::KeyringSecretMissing => "keyringSecretMissing",
            Self::PassphraseRequired => "passphraseRequired",
        }
    }
}

/// Why storage is [`StorageState::Unavailable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnavailableReason {
    /// No RAM-backed directory is available for the signal-cli runtime dir.
    NoRamDir,
    /// `snowdrop.lock` is already held by another instance.
    AlreadyRunning,
}

impl UnavailableReason {
    fn as_str(self) -> &'static str {
        match self {
            Self::NoRamDir => "noRamDir",
            Self::AlreadyRunning => "alreadyRunning",
        }
    }
}

/// `storage_setup`'s `mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SetupMode {
    Keyring,
    Passphrase,
}

/// `storage_unlock`'s `method`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnlockMethod {
    Recovery,
    Passphrase,
}

/// The internal state machine. Never serialized directly — every public
/// method reports through [`StorageStatus`] instead, so the UI always
/// re-renders from one flat shape.
enum StorageState {
    NeedsSetup,
    Locked {
        locked: keyslots::Locked,
        reason: LockedReason,
    },
    Unlocked {
        unlocked: keyslots::Unlocked,
    },
    Unavailable {
        reason: UnavailableReason,
    },
    /// Terminal for this process: [`StorageService::erase_all`] has run.
    /// Distinct from `NeedsSetup` so every other command can refuse with a
    /// clear "restart Snowdrop" error instead of quietly behaving as if
    /// nothing had ever been set up — the vault bridge and the
    /// single-instance lock are one-shot per process either way, so only a
    /// fresh process can actually return to `NeedsSetup`
    /// (docs/agents/ENCRYPTION.md, "Erase").
    Erased,
    /// Terminal for this process: [`StorageService::sign_out`] has run.
    /// Like `Erased`, every other command refuses until a restart — but
    /// unlike `Erased`, `keys.json` and the keyring entry are left alone, so
    /// a fresh process finds storage already set up (and, with a working
    /// keyring, unlocks the same way it did before) around a freshly empty
    /// vault (docs/agents/ENCRYPTION.md, "Sign out").
    SignedOut,
}

/// The one JSON shape every storage command returns (docs/agents/ENCRYPTION.md;
/// task contract). `reason` is only present for `locked`/`unavailable`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageStatus {
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    pub has_recovery: bool,
    pub has_passphrase: bool,
    pub has_keyring: bool,
    pub keyring_backend: &'static str,
    pub legacy_plaintext: bool,
    /// True when the data override (`app_id.rs`) is set. The other half of this
    /// flag — an external daemon currently connected — lives outside this
    /// module (it needs `Service`, task 4b's territory); `control::live_status`
    /// adds it before the status is shown.
    pub vault_disabled: bool,
    /// `true` only once [`StorageService::erase_all`] has run in this
    /// process: `state` still reads `"needsSetup"` (nothing is actually
    /// configured any more), but every other command refuses until the app
    /// restarts (docs/agents/ENCRYPTION.md, "Erase").
    pub restart_required: bool,
}

/// The signal-cli vault, runtime dir and single-instance lock, handed over
/// once to task 4b so it can build a `vault::VaultSession` around them. The
/// lock moves out (it's `InstanceLock::acquire`'s whole point — exactly one
/// live holder at a time), so this can only ever be called once per unlock.
pub type VaultSessionParts = (Vault, PathBuf, InstanceLock);

/// What [`StorageService::begin_erase`] hands its caller: everything the
/// hooks (run with no lock held — phase 2) and
/// [`StorageService::finish_erase`] (phase 3, re-locked) need, captured while
/// phase 1 still held the lock.
pub struct ErasePrep {
    /// Run with no lock held on this service — see
    /// [`StorageService::begin_erase`].
    pub hooks: Vec<EraseHook>,
    keyring_entry: Option<String>,
}

/// A pending silent keyring read: the keyring itself and the entry to read,
/// detached from the service so the (possibly long, prompt-bound) read runs
/// with no lock on the service held.
pub struct KeyringProbe<S: SecretStore> {
    slot: Arc<KeyringSlot<S>>,
    entry: String,
}

impl<S: SecretStore> KeyringProbe<S> {
    /// Blocks on the keyring (up to its own timeout).
    pub fn read(&self) -> Result<Option<Key32>, Error> {
        self.slot.get(&self.entry)
    }
}

/// Tries the silent keyring unlock of a shared service (what a first
/// `storage_status` does) without holding its mutex across the keyring read:
/// the lock is taken to decide and again to commit, never while waiting on
/// the OS keyring, so the vault bridge's `is_unlocked`/session-parts closures
/// and every other storage command stay responsive behind a locked-wallet
/// prompt. Concurrent callers queue on a separate gate, so the second finds
/// the first's result instead of prompting again.
pub fn silent_unlock<S: SecretStore>(storage: &std::sync::Mutex<StorageService<S>>) {
    let gate = storage.lock().expect("storage lock").silent_gate.clone();
    let _gate = gate.lock().expect("silent unlock gate");
    let Some(probe) = storage.lock().expect("storage lock").silent_probe() else {
        return;
    };
    let secret = probe.read();
    storage
        .lock()
        .expect("storage lock")
        .apply_silent_unlock(&probe, secret);
}

pub struct StorageService<S: SecretStore = KeyringStore> {
    paths: StoragePaths,
    keyring_slot: Arc<KeyringSlot<S>>,
    /// Held (not the service's own lock) while a silent unlock waits on the
    /// keyring, so two of them don't both prompt; see [`silent_unlock`].
    silent_gate: Arc<std::sync::Mutex<()>>,
    resolve_runtime_dir: RuntimeDirResolver,
    lock: Option<InstanceLock>,
    state: StorageState,
    on_erase: Vec<EraseHook>,
    /// A recovery slot whose code was shown but not confirmed saved
    /// ([`create_recovery`](StorageService::create_recovery)): memory only,
    /// never written, dropped by a new create, an unlock, an erase and a
    /// sign-out, and gone when the process ends.
    staged_recovery: Option<keyslots::StagedRecovery>,
}

impl<S: SecretStore> StorageService<S> {
    pub fn new(
        paths: StoragePaths,
        keyring_store: S,
        resolve_runtime_dir: RuntimeDirResolver,
    ) -> Self {
        Self {
            paths,
            keyring_slot: Arc::new(KeyringSlot::new(keyring_store)),
            silent_gate: Arc::new(std::sync::Mutex::new(())),
            resolve_runtime_dir,
            lock: None,
            state: StorageState::NeedsSetup,
            on_erase: Vec::new(),
            staged_recovery: None,
        }
    }

    /// Registers a callback run (synchronously) between
    /// [`begin_erase`](Self::begin_erase)/[`begin_sign_out`](Self::begin_sign_out)
    /// and their `finish_*` counterparts, before anything is deleted — task
    /// 4b hangs the signal-cli shutdown and vault discard off this.
    pub fn add_on_erase(&mut self, hook: impl Fn() + Send + Sync + 'static) {
        self.on_erase.push(Arc::new(hook));
    }

    /// For a call to the keyring with no lock on this held.
    pub fn keyring_slot(&self) -> Arc<KeyringSlot<S>> {
        Arc::clone(&self.keyring_slot)
    }

    /// Called once at app start: takes the single-instance lock and loads
    /// `keys.json`, if any, to establish the initial state. Only the lock's
    /// `AlreadyRunning` failure becomes a state ([`UnavailableReason::AlreadyRunning`]);
    /// any other failure (e.g. the app data dir itself is unreadable) is a
    /// genuine startup error.
    pub fn setup(&mut self) -> Result<(), Error> {
        match InstanceLock::acquire(&self.paths.app_data_dir) {
            Ok(lock) => self.lock = Some(lock),
            Err(e) if e.kind == ErrorKind::AlreadyRunning => {
                self.state = StorageState::Unavailable {
                    reason: UnavailableReason::AlreadyRunning,
                };
                return Ok(());
            }
            Err(e) => return Err(e),
        }

        self.state = match keyslots::load(&self.paths.keys_path)? {
            None => StorageState::NeedsSetup,
            Some(locked) => {
                // A placeholder reason: `try_unlock_silently` below replaces
                // it with a real classification (or clears it entirely) on
                // its very first run.
                let reason = if locked.has_keyring() {
                    LockedReason::KeyringUnavailable
                } else {
                    LockedReason::PassphraseRequired
                };
                StorageState::Locked { locked, reason }
            }
        };
        // The silent keyring unlock is left to [`silent_unlock`] (the first
        // `status`), so a locked keyring's prompt never holds up app start.
        Ok(())
    }

    /// The status the UI renders from. Tries a silent keyring unlock first
    /// when storage is currently `Locked` with a keyring slot to try —
    /// covers both "a fresh process starts up with the keyring already
    /// available" and "the keyring that was locked a moment ago just got
    /// unlocked by the OS's own prompt".
    pub fn status(&mut self) -> StorageStatus {
        self.try_unlock_silently();
        self.build_status()
    }

    /// The inline form of [`silent_unlock`], for callers that own the service
    /// outright (no lock around it to keep free): holds `&mut self` through
    /// the keyring read.
    fn try_unlock_silently(&mut self) {
        if let Some(probe) = self.silent_probe() {
            let secret = probe.read();
            self.apply_silent_unlock(&probe, secret);
        }
    }

    /// What a silent keyring unlock needs to read the keyring without the
    /// service: `None` unless storage is `Locked` with a keyring slot.
    fn silent_probe(&self) -> Option<KeyringProbe<S>> {
        let StorageState::Locked { locked, .. } = &self.state else {
            return None;
        };
        let entry = locked.keyring_entry()?;
        Some(KeyringProbe {
            slot: self.keyring_slot.clone(),
            entry,
        })
    }

    /// Commits what a [`KeyringProbe::read`] found, if storage is still
    /// `Locked` on the entry that was read (anything else moved on meanwhile
    /// and the result is dropped).
    fn apply_silent_unlock(
        &mut self,
        probe: &KeyringProbe<S>,
        secret: Result<Option<Key32>, Error>,
    ) {
        let still_ours = matches!(&self.state, StorageState::Locked { locked, .. } if locked.keyring_entry().as_deref() == Some(probe.entry.as_str()));
        if !still_ours {
            return;
        }
        let StorageState::Locked { locked, .. } =
            std::mem::replace(&mut self.state, StorageState::NeedsSetup)
        else {
            unreachable!("just matched Locked above")
        };
        match locked.unlock_with_keyring_secret(secret) {
            Ok(unlocked) => {
                if let Err(e) = self.finish_unlock(unlocked) {
                    log::warn!("storage: migration after a silent keyring unlock failed: {e}");
                }
            }
            Err(e) => {
                self.state = StorageState::Locked {
                    locked,
                    reason: classify_keyring_error(e.kind),
                }
            }
        }
    }

    /// The status as it is now, with no unlock attempt: for a caller that has
    /// just run [`silent_unlock`] and must not make [`status`](Self::status)
    /// read the keyring again under its lock.
    pub fn current_status(&self) -> StorageStatus {
        self.build_status()
    }

    fn build_status(&self) -> StorageStatus {
        let (has_keyring, has_recovery, has_passphrase) = self.flags();
        let legacy_plaintext = is_legacy_signal_cli_dir(&self.paths.app_data_dir);
        let (state, reason, restart_required) = match &self.state {
            StorageState::NeedsSetup => ("needsSetup", None, false),
            StorageState::Locked { reason, .. } => ("locked", Some(reason.as_str()), false),
            StorageState::Unlocked { .. } => ("unlocked", None, false),
            StorageState::Unavailable { reason } => ("unavailable", Some(reason.as_str()), false),
            StorageState::Erased => ("needsSetup", None, true),
            StorageState::SignedOut => ("needsSetup", None, true),
        };
        StorageStatus {
            state,
            reason,
            has_recovery,
            has_passphrase,
            has_keyring,
            keyring_backend: secrets::backend_name(),
            legacy_plaintext,
            vault_disabled: self.paths.external_override,
            restart_required,
        }
    }

    fn flags(&self) -> (bool, bool, bool) {
        match &self.state {
            StorageState::Locked { locked, .. } => (
                locked.has_keyring(),
                locked.has_recovery(),
                locked.has_passphrase(),
            ),
            StorageState::Unlocked { unlocked } => (
                unlocked.has_keyring(),
                unlocked.has_recovery(),
                unlocked.has_passphrase(),
            ),
            StorageState::NeedsSetup
            | StorageState::Unavailable { .. }
            | StorageState::Erased
            | StorageState::SignedOut => {
                // Best-effort: reading keys.json never needs the instance
                // lock, so this stays accurate even while `Unavailable`
                // (and, once erased, simply comes up empty — while, once
                // signed out, `keys.json` is still there to read).
                match keyslots::load(&self.paths.keys_path) {
                    Ok(Some(locked)) => (
                        locked.has_keyring(),
                        locked.has_recovery(),
                        locked.has_passphrase(),
                    ),
                    _ => (false, false, false),
                }
            }
        }
    }

    /// Every command but `status` refuses once storage has been erased or
    /// signed out of in this process — see [`StorageState::Erased`] and
    /// [`StorageState::SignedOut`].
    fn refuse_if_erased(&self) -> Result<(), Error> {
        match self.state {
            StorageState::Erased => Err(Error::new(
                ErrorKind::Config,
                "Local data was erased; restart Snowdrop to continue.",
            )),
            StorageState::SignedOut => Err(Error::new(
                ErrorKind::Config,
                "Signed out; restart Snowdrop to continue.",
            )),
            _ => Ok(()),
        }
    }

    /// The keyring account currently referenced by `keys.json`, if any —
    /// from whichever state actually has it in hand, falling back to a
    /// best-effort disk read the same way [`Self::flags`] does.
    fn current_keyring_entry(&self) -> Option<String> {
        match &self.state {
            StorageState::Locked { locked, .. } => locked.keyring_entry(),
            StorageState::Unlocked { unlocked } => unlocked.keyring_entry(),
            StorageState::NeedsSetup
            | StorageState::Unavailable { .. }
            | StorageState::Erased
            | StorageState::SignedOut => keyslots::load(&self.paths.keys_path)
                .ok()
                .flatten()
                .and_then(|locked| locked.keyring_entry()),
        }
    }

    /// `storage_setup`: first-time creation of `keys.json`. Fails if storage
    /// isn't currently `NeedsSetup`.
    pub fn setup_new(
        &mut self,
        mode: SetupMode,
        passphrase: Option<&str>,
    ) -> Result<StorageStatus, Error> {
        self.refuse_if_erased()?;
        if !matches!(self.state, StorageState::NeedsSetup) {
            return Err(Error::new(
                ErrorKind::Config,
                "Storage has already been set up.",
            ));
        }
        let mut failures = Vec::new();
        remove_databases(&self.paths.databases, &mut failures);
        if let Some(failure) = failures.first() {
            return Err(Error::new(
                ErrorKind::Internal,
                format!("Old data is in the way: {failure}"),
            ));
        }
        let unlocked = match mode {
            SetupMode::Keyring => {
                keyslots::init_with_keyring(&self.paths.keys_path, &self.keyring_slot)?
            }
            SetupMode::Passphrase => {
                let passphrase = passphrase.filter(|p| !p.is_empty()).ok_or_else(|| {
                    Error::new(
                        ErrorKind::Config,
                        "A passphrase is required for passphrase mode.",
                    )
                })?;
                keyslots::init_with_passphrase(&self.paths.keys_path, passphrase)?
            }
        };
        self.finish_unlock(unlocked)?;
        Ok(self.build_status())
    }

    /// `storage_unlock`. On a wrong secret, storage stays exactly as it was
    /// (nothing is written to `self.state`) and the `AuthFailed`/`SlotMissing`
    /// error propagates. With `remember`, a failed keyring enrolment is
    /// logged, not returned — the unlock itself already succeeded.
    pub fn unlock(
        &mut self,
        method: UnlockMethod,
        secret: &str,
        remember: bool,
    ) -> Result<StorageStatus, Error> {
        self.refuse_if_erased()?;
        let StorageState::Locked { locked, .. } = &self.state else {
            return Err(Error::new(ErrorKind::Config, "Storage isn't locked."));
        };
        let mut unlocked = match method {
            UnlockMethod::Recovery => locked.unlock_recovery(secret)?,
            UnlockMethod::Passphrase => locked.unlock_passphrase(secret)?,
        };
        if remember {
            match unlocked.enroll_keyring_and_save(&self.keyring_slot) {
                Ok(Some(old_entry)) => {
                    if let Err(e) = self.keyring_slot.delete(&old_entry) {
                        log::warn!("storage: couldn't remove the superseded keyring entry: {e}");
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    log::warn!(
                        "storage: couldn't remember this device (enrol a keyring slot): {e}"
                    );
                }
            }
        }
        self.finish_unlock(unlocked)?;
        Ok(self.build_status())
    }

    /// `storage_create_recovery`, phase one: makes a recovery key and returns
    /// its plaintext code exactly once, but writes nothing — the slot is only
    /// staged in memory until [`confirm_recovery`](Self::confirm_recovery), so
    /// a window closed before the user saved the code leaves no slot nobody
    /// can open (and a recovery key already in place stays valid). A second
    /// create drops the first staged slot. Never logged — callers must not
    /// log it either.
    pub fn create_recovery(&mut self) -> Result<(RecoveryCode, StorageStatus), Error> {
        self.refuse_if_erased()?;
        let StorageState::Unlocked { unlocked } = &self.state else {
            return Err(Error::new(
                ErrorKind::Config,
                "Storage must be unlocked to create a recovery code.",
            ));
        };
        self.staged_recovery = None;
        let (code, staged) = unlocked.stage_recovery()?;
        self.staged_recovery = Some(staged);
        Ok((code, self.build_status()))
    }

    /// `storage_confirm_recovery`, phase two: the user has saved the code, so
    /// the staged slot is written (replacing any earlier recovery slot only
    /// now). Refuses when nothing is staged. A failed save changes nothing and
    /// keeps the staged slot, so confirming can be tried again.
    pub fn confirm_recovery(&mut self) -> Result<StorageStatus, Error> {
        self.refuse_if_erased()?;
        let StorageState::Unlocked { unlocked } = &mut self.state else {
            return Err(Error::new(
                ErrorKind::Config,
                "Storage must be unlocked to confirm a recovery code.",
            ));
        };
        let Some(staged) = self.staged_recovery.take() else {
            return Err(Error::new(
                ErrorKind::Config,
                "There is no new recovery key waiting to be confirmed.",
            ));
        };
        if let Err(e) = unlocked.change_and_save(|u| {
            u.commit_recovery(&staged);
            Ok(())
        }) {
            self.staged_recovery = Some(staged);
            return Err(e);
        }
        Ok(self.build_status())
    }

    pub fn remove_recovery(&mut self) -> Result<StorageStatus, Error> {
        self.refuse_if_erased()?;
        let StorageState::Unlocked { unlocked } = &mut self.state else {
            return Err(Error::new(ErrorKind::Config, "Storage must be unlocked."));
        };
        unlocked.change_and_save(super::keyslots::Unlocked::remove_recovery)?;
        Ok(self.build_status())
    }

    pub fn set_passphrase(&mut self, passphrase: Option<&str>) -> Result<StorageStatus, Error> {
        self.refuse_if_erased()?;
        let StorageState::Unlocked { unlocked } = &mut self.state else {
            return Err(Error::new(ErrorKind::Config, "Storage must be unlocked."));
        };
        unlocked.change_and_save(|u| u.set_passphrase(passphrase))?;
        Ok(self.build_status())
    }

    pub fn enroll_keyring(&mut self) -> Result<StorageStatus, Error> {
        self.refuse_if_erased()?;
        let StorageState::Unlocked { unlocked } = &mut self.state else {
            return Err(Error::new(ErrorKind::Config, "Storage must be unlocked."));
        };
        let old_entry = unlocked.enroll_keyring_and_save(&self.keyring_slot)?;
        if let Some(old_entry) = old_entry
            && let Err(e) = self.keyring_slot.delete(&old_entry)
        {
            log::warn!("storage: couldn't remove the superseded keyring entry: {e}");
        }
        Ok(self.build_status())
    }

    /// The 32-byte web cache key, only while `Unlocked` (docs/agents/ENCRYPTION.md,
    /// "Web cache").
    pub fn webcache_key(&self) -> Option<[u8; 32]> {
        match &self.state {
            StorageState::Unlocked { unlocked } => Some(*unlocked.webcache_key().as_bytes()),
            _ => None,
        }
    }

    /// Hands the vault, its runtime dir and the single-instance lock to task
    /// 4b, which builds a `vault::VaultSession` around them. Fails with
    /// `StorageLocked` when storage isn't `Unlocked` (or the lock has already
    /// been handed over), and with the real error (`NoRamDir`, a vault that
    /// won't open, ...) when something else is wrong. The lock is taken last,
    /// so a failure here never consumes it.
    pub fn vault_session_parts(&mut self) -> Result<VaultSessionParts, Error> {
        let StorageState::Unlocked { unlocked } = &self.state else {
            return Err(Error::new(
                ErrorKind::StorageLocked,
                "Unlock local storage before connecting.",
            ));
        };
        let vault_id = unlocked.vault_id()?;
        let vault = Vault::open(&self.paths.vault_dir, unlocked.vault_key(), vault_id)?;
        let runtime_dir = (self.resolve_runtime_dir)()?;
        let lock = self.lock.take().ok_or_else(|| {
            Error::new(
                ErrorKind::StorageLocked,
                "Unlock local storage before connecting.",
            )
        })?;
        Ok((vault, runtime_dir, lock))
    }

    /// Phase 1 of `storage_erase_all` (docs/agents/ENCRYPTION.md, "Erase"):
    /// validates the confirmation string and, before anything on disk is
    /// touched, captures the keyring account `keys.json` currently names —
    /// once `keys_path` is gone there's no other way to know which account
    /// was ours — plus the hooks to run. Nothing is deleted or latched yet.
    ///
    /// This takes `&self`, not `&mut self`, so `control::erase_all`
    /// can lock the outer `Mutex<StorageService>` just
    /// for this call, run the returned [`ErasePrep::hooks`] with that lock
    /// released, and only re-lock for [`finish_erase`](Self::finish_erase).
    /// That split fixes a real deadlock: a hook here (task 4b's
    /// stop-signal-cli-then-discard) calls back into `Service`, which locks
    /// its own `active` mutex to stop the backend — and `Service::connect`
    /// holds that very lock while calling back into storage to resolve the
    /// vault's spawn dir. Two locks taken in opposite orders on two threads
    /// deadlock the moment both are in flight together; never holding
    /// storage's lock while a hook runs breaks that cycle.
    pub fn begin_erase(&self, confirm: &str) -> Result<ErasePrep, Error> {
        self.refuse_if_erased()?;
        if confirm != "ERASE" {
            return Err(Error::new(
                ErrorKind::Config,
                "Type ERASE to confirm erasing all local data.",
            ));
        }
        // From here on nothing may write `snowdrop.log` again: the next log
        // line would recreate the file `finish_erase` deletes.
        crate::applog::stop_file_logging();
        Ok(ErasePrep {
            keyring_entry: self.current_keyring_entry(),
            hooks: self.on_erase.clone(),
        })
    }

    /// Phase 3 of `storage_erase_all`, re-locked after phase 2 (the caller
    /// running `prep.hooks` with no lock held — see
    /// [`begin_erase`](Self::begin_erase)). Best-effort: every item is
    /// attempted even if an earlier one failed, and every failure is
    /// collected rather than surfaced as a hard stop. Leaves storage in the
    /// terminal [`StorageState::Erased`] state, not `NeedsSetup` — only a
    /// fresh process can return to that.
    pub fn finish_erase(&mut self, prep: ErasePrep) -> Result<(StorageStatus, Vec<String>), Error> {
        let mut failures = Vec::new();
        remove_dir_best_effort(&self.paths.vault_dir, &mut failures);
        if let Ok(runtime_dir) = (self.resolve_runtime_dir)() {
            remove_dir_best_effort(&runtime_dir, &mut failures);
        }
        remove_databases(&self.paths.databases, &mut failures);
        remove_file_best_effort(&self.paths.keys_path, &mut failures);
        // Deletes the one account `keys.json` referenced. The `keyring`
        // crate exposes no cross-backend way to enumerate every
        // `keyslot-*` account for this service, so any other leftover from
        // an aborted enrolment is simply left behind — harmless, since
        // nothing references it (docs/agents/ENCRYPTION.md, "Key hierarchy").
        if let Some(entry) = prep.keyring_entry
            && let Err(e) = self.keyring_slot.delete(&entry)
        {
            // Without `keys.json` the secret opens nothing, and "Start fresh" is offered exactly when the
            // keyring is gone: nothing the user would have to clean up.
            if self.paths.keys_path.exists() {
                failures.push(format!("keyring entry: {e}"));
            } else {
                log::warn!("storage: erase left the keyring entry behind: {e}");
            }
        }
        remove_dir_best_effort(
            &legacy_signal_cli_dir(&self.paths.app_data_dir),
            &mut failures,
        );
        // The installed signal-cli binary (and any in-progress download) —
        // sign-out deliberately leaves this alone (see `bin_dir`'s docs), but
        // an erase wipes everything Snowdrop manages in the app data dir.
        remove_dir_best_effort(&bin_dir(&self.paths.app_data_dir), &mut failures);
        if let Some(log_file) = self.paths.log_file.clone() {
            remove_log_files_best_effort(&log_file, &mut failures);
        }
        // The plain config folder too (docs/agents/ENCRYPTION.md, "Two tiers"). A symlink to a dotfiles
        // folder is only unlinked; sign-out leaves all of it.
        if let Some(config_dir) = self.paths.config_dir.clone() {
            failures.extend(crate::configdir::erase_config_dir(&config_dir));
        }

        // Erase and sign-out release the lock while their hooks run, so the
        // other may have finished first: an erase still wins over sign-out
        // (it deleted strictly more), and a terminal state is never undone.
        self.state = StorageState::Erased;
        self.staged_recovery = None;
        Ok((self.build_status(), failures))
    }

    /// `begin_erase` + running the hooks + `finish_erase`, with nothing
    /// released in between: fine for a direct, single-threaded caller (this
    /// module's own tests below). `control::erase_all` calls
    /// `begin_erase`/`finish_erase` directly instead, with the lock released
    /// across the hooks — see [`begin_erase`](Self::begin_erase) for why.
    #[cfg(test)]
    pub fn erase_all(&mut self, confirm: &str) -> Result<(StorageStatus, Vec<String>), Error> {
        let prep = self.begin_erase(confirm)?;
        for hook in &prep.hooks {
            hook();
        }
        self.finish_erase(prep)
    }

    /// Phase 1 of `storage_sign_out` — the same split as, and for the same
    /// deadlock-avoiding reason as, [`begin_erase`](Self::begin_erase)/
    /// [`finish_erase`](Self::finish_erase): validates that storage is
    /// actually `Unlocked` and hands back the hooks to run with no lock held
    /// on this service.
    pub fn begin_sign_out(&self) -> Result<Vec<EraseHook>, Error> {
        self.refuse_if_erased()?;
        if !matches!(self.state, StorageState::Unlocked { .. }) {
            return Err(Error::new(
                ErrorKind::Config,
                "Storage must be unlocked to sign out.",
            ));
        }
        // As in `begin_erase`: a later line would recreate the log `finish_sign_out` deletes.
        crate::applog::stop_file_logging();
        Ok(self.on_erase.clone())
    }

    /// Phase 3 of `storage_sign_out`, re-locked after phase 2 (the caller
    /// running the hooks [`begin_sign_out`](Self::begin_sign_out) returned,
    /// with no lock held): wipes the vault's manifests, blobs and RAM-backed
    /// runtime dir, but deliberately keeps `keys.json` and the keyring
    /// entry, so storage stays set up and (with a working keyring) unlocks
    /// the same way it did before, around a freshly empty vault. Like
    /// `finish_erase`, latches a terminal, restart-required state — the
    /// vault bridge and the single-instance lock are one-shot per process,
    /// so only a fresh process can open a vault again.
    pub fn finish_sign_out(&mut self) -> Result<(StorageStatus, Vec<String>), Error> {
        let mut failures = Vec::new();
        remove_dir_best_effort(&self.paths.vault_dir, &mut failures);
        if let Ok(runtime_dir) = (self.resolve_runtime_dir)() {
            remove_dir_best_effort(&runtime_dir, &mut failures);
        }
        // Like erase, the log is wiped too (it may hold a redacted trace of
        // this account's history) — only keys.json and the keyring entry
        // are left exactly as they are, the whole point of signing out
        // rather than erasing.
        if let Some(log_file) = self.paths.log_file.clone() {
            remove_log_files_best_effort(&log_file, &mut failures);
        }
        for failure in &failures {
            log::warn!("storage: sign out couldn't remove {failure}");
        }

        // First terminal state wins: don't overwrite an erase that finished
        // while this sign-out's hooks ran with the lock released.
        if !matches!(self.state, StorageState::Erased) {
            self.state = StorageState::SignedOut;
        }
        self.staged_recovery = None;
        Ok((self.build_status(), failures))
    }

    /// `begin_sign_out` + running the hooks + `finish_sign_out`, with
    /// nothing released in between: fine for a direct, single-threaded
    /// caller (this module's own tests below). `control::sign_out`
    /// calls `begin_sign_out`/`finish_sign_out` directly
    /// instead, with the lock released across the hooks — see
    /// [`begin_erase`](Self::begin_erase) for why.
    #[cfg(test)]
    pub fn sign_out(&mut self) -> Result<(StorageStatus, Vec<String>), Error> {
        let hooks = self.begin_sign_out()?;
        for hook in &hooks {
            hook();
        }
        self.finish_sign_out()
    }

    /// Common tail of every path that reaches `Unlocked` (first-time setup,
    /// an explicit unlock, or a silent keyring one): commits the new state,
    /// then migrates a legacy plaintext signal-cli dir if one is waiting.
    fn finish_unlock(&mut self, unlocked: keyslots::Unlocked) -> Result<(), Error> {
        self.state = StorageState::Unlocked { unlocked };
        self.staged_recovery = None;
        self.migrate_legacy_if_needed()
    }

    fn migrate_legacy_if_needed(&mut self) -> Result<(), Error> {
        let (vault_key, vault_id) = match &self.state {
            StorageState::Unlocked { unlocked } => (unlocked.vault_key(), unlocked.vault_id()?),
            _ => return Ok(()),
        };
        match self.migrate_legacy(vault_key, vault_id) {
            Ok(()) => Ok(()),
            Err(e) if e.kind == ErrorKind::NoRamDir => {
                self.state = StorageState::Unavailable {
                    reason: UnavailableReason::NoRamDir,
                };
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// docs/agents/ENCRYPTION.md, "Migration": syncs the legacy dir straight into
    /// the vault (`Vault::sync` takes any dir, not just the real runtime
    /// one, and only ever reads `ALLOWED_TOP_DIRS` out of it — see that
    /// constant's docs), verifies by restoring into a scratch spot under the
    /// real RAM-backed runtime dir and comparing hashes, and only then
    /// deletes the four subtrees it imported. Skipped entirely when
    /// the data override (`app_id.rs`) points signal-cli somewhere outside
    /// Snowdrop's management, when `legacy_dir` doesn't actually look like
    /// signal-cli's own data (no `data/` subdirectory —
    /// `is_legacy_signal_cli_dir`), or when the vault already has a
    /// manifest.
    fn migrate_legacy(&self, vault_key: Key32, vault_id: [u8; 16]) -> Result<(), Error> {
        if self.paths.external_override {
            return Ok(());
        }
        let legacy_dir = legacy_signal_cli_dir(&self.paths.app_data_dir);
        if !is_legacy_signal_cli_dir(&self.paths.app_data_dir) {
            return Ok(());
        }
        // Never migrate into a vault that already has data: that means an
        // account was already linked and synced through Snowdrop, and blindly
        // importing a second, unrelated plaintext directory on top of it
        // could only corrupt or shadow real data. Leave the legacy dir
        // exactly as it is. (A new vault's empty generation 0 is not data;
        // an unreadable manifest is.)
        let vault = Vault::open(&self.paths.vault_dir, vault_key, vault_id)?;
        if vault.has_data() {
            // Unless that data is this very directory: a migration that stopped before it could delete the
            // plaintext. Then the vault holds every file of it, and the job is finished now.
            if let Err(e) = self.check_migrated(&vault, &legacy_dir) {
                log::warn!(
                    "storage: a legacy plaintext signal-cli directory exists at {} but the vault already has other data; leaving it untouched ({e}).",
                    legacy_dir.display()
                );
                return Ok(());
            }
        } else {
            // Checked first: without it nothing can be verified, so nothing should be imported yet.
            (self.resolve_runtime_dir)()?;
            vault.sync(&legacy_dir)?;
            self.check_migrated(&vault, &legacy_dir)?;
        }

        // Only the subtrees `Vault::sync` actually imported are removed —
        // never the whole `legacy_dir` — since it may hold something else
        // Snowdrop doesn't manage, and migration must never delete that.
        // `data` goes last: it is what marks the directory as legacy data, so an interrupted delete is resumed.
        for name in crate::vault::ALLOWED_TOP_DIRS.iter().rev() {
            let subtree = legacy_dir.join(name);
            if subtree.exists() {
                fs::remove_dir_all(&subtree).map_err(|e| io_err(&subtree, e))?;
            }
        }
        log::info!("storage: migrated a legacy plaintext signal-cli directory into the vault.");
        Ok(())
    }

    /// Restores the vault into a scratch spot in RAM and checks that it holds every file of `legacy_dir`.
    fn check_migrated(&self, vault: &Vault, legacy_dir: &Path) -> Result<(), Error> {
        let verify_dir = (self.resolve_runtime_dir)()?.join(".migration-verify");
        let _ = fs::remove_dir_all(&verify_dir);
        let checked = vault
            .restore(&verify_dir, |_| true)
            .and_then(|_| verify_migration(legacy_dir, &verify_dir));
        // Whatever the outcome: it is a decrypted copy.
        let removed = fs::remove_dir_all(&verify_dir);
        checked?;
        removed.map_err(|e| io_err(&verify_dir, e))
    }
}

fn classify_keyring_error(kind: ErrorKind) -> LockedReason {
    match kind {
        ErrorKind::KeyringLocked => LockedReason::KeyringLocked,
        ErrorKind::KeyringUnavailable => LockedReason::KeyringUnavailable,
        // Corrupt, missing, or (in principle, though `has_keyring` already
        // gated this call) no slot at all, or a secret that's simply
        // wrong/stale: all point the unlock screen the same way — the
        // keyring can't open this vault right now.
        _ => LockedReason::KeyringSecretMissing,
    }
}

fn io_err(path: &Path, e: io::Error) -> Error {
    Error::new(ErrorKind::Internal, format!("{}: {e}", path.display()))
}

fn remove_dir_best_effort(dir: &Path, failures: &mut Vec<String>) {
    if let Err(e) = fs::remove_dir_all(dir)
        && e.kind() != io::ErrorKind::NotFound
    {
        failures.push(format!("{}: {e}", dir.display()));
    }
}

fn remove_file_best_effort(path: &Path, failures: &mut Vec<String>) {
    if let Err(e) = fs::remove_file(path)
        && e.kind() != io::ErrorKind::NotFound
    {
        failures.push(format!("{}: {e}", path.display()));
    }
}

/// Removes each database with what `SQLite` keeps beside it.
fn remove_databases(databases: &[PathBuf], failures: &mut Vec<String>) {
    for database in databases {
        for beside in ["", "-wal", "-shm"] {
            let mut file = database.as_os_str().to_owned();
            file.push(beside);
            remove_file_best_effort(Path::new(&file), failures);
        }
    }
}

/// Removes `log_file` and its rotated `.1` sibling (`logfile::LogFile`'s own
/// rotation scheme), best-effort. Shared by erase and sign-out: both must
/// leave no trace of this account's (possibly months of) history sitting
/// in the log, even though only erase also touches `keys.json` and the
/// keyring entry.
fn remove_log_files_best_effort(log_file: &Path, failures: &mut Vec<String>) {
    remove_file_best_effort(log_file, failures);
    let mut rotated = log_file.as_os_str().to_owned();
    rotated.push(".1");
    remove_file_best_effort(Path::new(&rotated), failures);
}

/// signal-cli's own sidecars, skipped on both sides of the comparison
/// (`vault::sync` never tracks them in the first place — see
/// `vault::sync`'s `is_sidecar` — so they'd otherwise look like files the
/// restore "lost").
fn is_sync_sidecar(name: &str) -> bool {
    name.ends_with("-wal") || name.ends_with("-shm") || name.ends_with("-journal")
}

/// Confirms every file under `legacy_dir`'s allowlisted subtrees
/// (`vault::ALLOWED_TOP_DIRS` — the only ones `Vault::sync` ever reads) made
/// it into `restored_dir` with the same content. `SQLite` databases are
/// exempted from the byte-for-byte check: the online backup API
/// (docs/agents/ENCRYPTION.md, "Sync") folds in any WAL content, so a `.db` file's
/// bytes can legitimately differ from the original even though the data is
/// unchanged. Every other file must match exactly.
fn verify_migration(legacy_dir: &Path, restored_dir: &Path) -> Result<(), Error> {
    let legacy = collect_allowlisted_file_hashes(legacy_dir)?;
    // `restored_dir` only ever holds allowlisted entries in the first place
    // (`Vault::restore` never restores anything else), so this needs no
    // equivalent filtering.
    let restored = collect_file_hashes(restored_dir)?;
    let mismatch = || {
        Error::new(
            ErrorKind::Internal,
            "signal-cli migration verification failed: the restored data doesn't match the legacy directory.",
        )
    };
    // Every legacy file must be there; the vault may hold more, when a delete was interrupted half way.
    for (relpath, legacy_hash) in &legacy {
        match restored.get(relpath) {
            Some(hash) if hash == legacy_hash || relpath.ends_with(".db") => {}
            _ => return Err(mismatch()),
        }
    }
    Ok(())
}

/// Like [`collect_file_hashes`], but only descends into `dir`'s allowlisted
/// subtrees (`vault::ALLOWED_TOP_DIRS`) — so anything else `legacy_dir`
/// happens to hold (an installed binary, unrelated leftovers) never makes
/// migration's verification look like data loss, since it was never
/// migrated in the first place.
fn collect_allowlisted_file_hashes(dir: &Path) -> Result<BTreeMap<String, String>, Error> {
    let mut out = BTreeMap::new();
    for name in crate::vault::ALLOWED_TOP_DIRS {
        collect_file_hashes_into(dir, &dir.join(name), &mut out)?;
    }
    Ok(out)
}

fn collect_file_hashes(dir: &Path) -> Result<BTreeMap<String, String>, Error> {
    let mut out = BTreeMap::new();
    collect_file_hashes_into(dir, dir, &mut out)?;
    Ok(out)
}

fn collect_file_hashes_into(
    root: &Path,
    dir: &Path,
    out: &mut BTreeMap<String, String>,
) -> Result<(), Error> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_err(dir, e)),
    };
    for entry in entries {
        let entry = entry.map_err(|e| io_err(dir, e))?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|e| io_err(&path, e))?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            collect_file_hashes_into(root, &path, out)?;
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_sync_sidecar(&name) {
            continue;
        }
        let Some(relpath) = path.strip_prefix(root).ok().and_then(|p| p.to_str()) else {
            continue;
        };
        let bytes = fs::read(&path).map_err(|e| io_err(&path, e))?;
        out.insert(relpath.replace('\\', "/"), sha256_hex(&bytes));
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::FakeStore;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // `Arc<FakeStore>` (via `secrets::SecretStore`'s blanket impl for `Arc<T>`)
    // lets two `StorageService`s in the same test share one fake keyring,
    // simulating "the same OS keyring, a different process".

    /// Removed on drop (rather than left under `/tmp/snowdrop-*` forever).
    fn temp_dir(name: &str) -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix(&format!(
                "snowdrop-storage-test-{}-{name}-",
                std::process::id()
            ))
            .tempdir()
            .unwrap()
    }

    /// A runtime-dir resolver backed by an ordinary temp dir (not real
    /// tmpfs) — fine for tests, which never check the filesystem type
    /// itself (that's `vault::runtime`'s own, already-tested job).
    fn fake_runtime_resolver(dir: PathBuf) -> RuntimeDirResolver {
        Box::new(move || {
            fs::create_dir_all(&dir).map_err(|e| Error::new(ErrorKind::Internal, e.to_string()))?;
            Ok(dir.clone())
        })
    }

    fn always_no_ram_dir() -> RuntimeDirResolver {
        Box::new(|| Err(Error::new(ErrorKind::NoRamDir, "no RAM dir in this test")))
    }

    struct Fixture {
        base: tempfile::TempDir,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            Self {
                base: temp_dir(name),
            }
        }

        fn paths(&self) -> StoragePaths {
            self.paths_with_override(false)
        }

        fn paths_with_override(&self, external_override: bool) -> StoragePaths {
            StoragePaths::new(
                self.base.path().join("app-data"),
                Some(self.base.path().join("signal-cli.log")),
                external_override,
            )
        }

        fn service(&self) -> StorageService<Arc<FakeStore>> {
            self.service_with(Arc::new(FakeStore::new()))
        }

        fn service_with(&self, store: Arc<FakeStore>) -> StorageService<Arc<FakeStore>> {
            let runtime = self.base.path().join("runtime");
            StorageService::new(self.paths(), store, fake_runtime_resolver(runtime))
        }

        fn service_with_override(&self) -> StorageService<Arc<FakeStore>> {
            let runtime = self.base.path().join("runtime");
            StorageService::new(
                self.paths_with_override(true),
                Arc::new(FakeStore::new()),
                fake_runtime_resolver(runtime),
            )
        }

        fn service_no_ram_dir(&self) -> StorageService<Arc<FakeStore>> {
            StorageService::new(
                self.paths(),
                Arc::new(FakeStore::new()),
                always_no_ram_dir(),
            )
        }
    }

    /// The app's databases, each with what is beside it, and a service that knows of them.
    fn with_databases(fx: &Fixture) -> (StorageService<Arc<FakeStore>>, impl Fn(bool)) {
        let files: Vec<_> = ["records.db", "messages.db"]
            .iter()
            .flat_map(|name| ["", "-wal", "-shm"].map(|beside| format!("{name}{beside}")))
            .map(|name| fx.base.path().join("app-data").join(name))
            .collect();
        for file in &files {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "sealed").unwrap();
        }
        let databases = vec![files[0].clone(), files[3].clone()];
        let runtime = fx.base.path().join("runtime");
        let service = StorageService::new(
            fx.paths().with_databases(databases),
            Arc::new(FakeStore::new()),
            fake_runtime_resolver(runtime),
        );
        let are_there = move |there: bool| {
            for file in &files {
                assert_eq!(file.exists(), there, "{}", file.display());
            }
        };
        (service, are_there)
    }

    #[test]
    fn databases_of_an_earlier_key_go_when_there_is_a_new_one() {
        let fx = Fixture::new("databases-setup");
        let (mut svc, are_there) = with_databases(&fx);
        svc.setup().unwrap();
        // Looking is not enough: the user may still find the keys.
        are_there(true);
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        are_there(false);
    }

    #[test]
    fn erasing_takes_the_databases_and_signing_out_leaves_them() {
        for erases in [true, false] {
            let fx = Fixture::new("databases-end");
            let mut svc = fx.service();
            svc.setup().unwrap();
            svc.setup_new(SetupMode::Passphrase, Some("a long passphrase"))
                .unwrap();
            drop(svc);
            let (mut svc, are_there) = with_databases(&fx);
            svc.setup().unwrap();
            if erases {
                svc.erase_all("ERASE").unwrap();
            } else {
                svc.unlock(UnlockMethod::Passphrase, "a long passphrase", false)
                    .unwrap();
                svc.sign_out().unwrap();
            }
            are_there(!erases);
        }
    }

    #[test]
    fn needs_setup_with_nothing_on_disk() {
        let fx = Fixture::new("needs-setup");
        let mut svc = fx.service();
        svc.setup().unwrap();
        let status = svc.status();
        assert_eq!(status.state, "needsSetup");
        assert!(!status.has_keyring);
    }

    #[test]
    fn setup_then_status_is_unlocked() {
        let fx = Fixture::new("setup-unlocked");
        let mut svc = fx.service();
        svc.setup().unwrap();
        let status = svc.setup_new(SetupMode::Keyring, None).unwrap();
        assert_eq!(status.state, "unlocked");
        assert!(status.has_keyring);
        assert!(!status.has_recovery);
        assert!(!status.has_passphrase);
        assert_eq!(svc.status().state, "unlocked");
    }

    #[test]
    fn a_fresh_process_with_the_keyring_auto_unlocks() {
        let fx = Fixture::new("fresh-process");
        let store = Arc::new(FakeStore::new());

        let mut first = fx.service_with(store.clone());
        first.setup().unwrap();
        first.setup_new(SetupMode::Keyring, None).unwrap();
        drop(first); // the previous "process" exits, releasing the instance lock

        // A brand new `StorageService`, same paths, same (still-populated)
        // keyring: simulates relaunching the app.
        let mut second = fx.service_with(store);
        second.setup().unwrap();
        assert_eq!(second.status().state, "unlocked");
    }

    #[test]
    fn a_deleted_keyring_secret_locks_then_recovery_with_remember_reenrolls() {
        let fx = Fixture::new("secret-missing");
        let store = Arc::new(FakeStore::new());

        let mut first = fx.service_with(store.clone());
        first.setup().unwrap();
        first.setup_new(SetupMode::Keyring, None).unwrap();
        let (code, _) = first.create_recovery().unwrap();
        first.confirm_recovery().unwrap();
        drop(first); // the previous "process" exits, releasing the instance lock

        // The keyring secret disappears (a wiped keyring, or a fresh
        // provider that took over): simulated with a brand new FakeStore.
        let fresh_store = Arc::new(FakeStore::new());
        let mut second = fx.service_with(fresh_store.clone());
        second.setup().unwrap();
        let status = second.status();
        assert_eq!(status.state, "locked");
        assert_eq!(status.reason, Some("keyringSecretMissing"));
        assert!(status.has_recovery);

        let status = second
            .unlock(UnlockMethod::Recovery, &code.to_string(), true)
            .unwrap();
        assert_eq!(status.state, "unlocked");
        assert!(status.has_keyring);
        // The new keyring provider now holds a secret: a later relaunch
        // auto-unlocks through it too.
        assert_eq!(fresh_store.account_count(), 1);
        drop(second); // the previous "process" exits, releasing the instance lock
        let mut third = fx.service_with(fresh_store);
        third.setup().unwrap();
        assert_eq!(third.status().state, "unlocked");
    }

    #[test]
    fn a_created_recovery_key_is_only_staged_until_it_is_confirmed() {
        let fx = Fixture::new("recovery-staged");
        let paths = fx.paths();
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        let on_disk = fs::read(&paths.keys_path).unwrap();

        let (code, status) = svc.create_recovery().unwrap();
        // Nothing is written: closing the window now leaves no slot nobody can open.
        assert!(!status.has_recovery);
        assert!(!svc.status().has_recovery);
        assert_eq!(fs::read(&paths.keys_path).unwrap(), on_disk);
        assert!(
            keyslots::load(&paths.keys_path)
                .unwrap()
                .unwrap()
                .unlock_recovery(&code.to_string())
                .is_err()
        );

        let status = svc.confirm_recovery().unwrap();
        assert!(status.has_recovery);
        assert!(
            keyslots::load(&paths.keys_path)
                .unwrap()
                .unwrap()
                .unlock_recovery(&code.to_string())
                .is_ok()
        );
        // Confirmed once: a second confirm has nothing waiting.
        assert_eq!(svc.confirm_recovery().unwrap_err().kind, ErrorKind::Config);
    }

    #[test]
    fn a_replacement_recovery_key_leaves_the_old_one_valid_until_it_is_confirmed() {
        let fx = Fixture::new("recovery-replace");
        let paths = fx.paths();
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        let (old, _) = svc.create_recovery().unwrap();
        svc.confirm_recovery().unwrap();

        let (new, _) = svc.create_recovery().unwrap();
        let before_confirm = keyslots::load(&paths.keys_path).unwrap().unwrap();
        assert!(
            before_confirm.unlock_recovery(&old.to_string()).is_ok(),
            "the old key still works"
        );
        assert!(before_confirm.unlock_recovery(&new.to_string()).is_err());
        assert!(svc.status().has_recovery);

        svc.confirm_recovery().unwrap();
        let after = keyslots::load(&paths.keys_path).unwrap().unwrap();
        assert!(after.unlock_recovery(&new.to_string()).is_ok());
        assert!(
            after.unlock_recovery(&old.to_string()).is_err(),
            "the old key is replaced only now"
        );
    }

    #[test]
    fn a_second_create_drops_the_first_staged_key() {
        let fx = Fixture::new("recovery-restaged");
        let paths = fx.paths();
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        let (first, _) = svc.create_recovery().unwrap();
        let (second, _) = svc.create_recovery().unwrap();
        svc.confirm_recovery().unwrap();
        let locked = keyslots::load(&paths.keys_path).unwrap().unwrap();
        assert!(locked.unlock_recovery(&second.to_string()).is_ok());
        assert!(locked.unlock_recovery(&first.to_string()).is_err());
    }

    #[test]
    fn confirming_with_nothing_staged_is_refused() {
        let fx = Fixture::new("recovery-nothing-staged");
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        assert_eq!(svc.confirm_recovery().unwrap_err().kind, ErrorKind::Config);
        assert!(!svc.status().has_recovery);
    }

    #[test]
    fn a_staged_recovery_key_is_gone_after_the_process_ends() {
        let fx = Fixture::new("recovery-restart");
        let paths = fx.paths();
        let store = Arc::new(FakeStore::new());
        let mut first = fx.service_with(store.clone());
        first.setup().unwrap();
        first.setup_new(SetupMode::Keyring, None).unwrap();
        let (code, _) = first.create_recovery().unwrap();
        drop(first);
        let mut second = fx.service_with(store);
        second.setup().unwrap();
        assert!(!second.status().has_recovery);
        assert_eq!(
            second.confirm_recovery().unwrap_err().kind,
            ErrorKind::Config
        );
        assert!(
            keyslots::load(&paths.keys_path)
                .unwrap()
                .unwrap()
                .unlock_recovery(&code.to_string())
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_confirm_save_keeps_the_staged_key_for_another_try() {
        let fx = Fixture::new("recovery-confirm-fails");
        let paths = fx.paths();
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        let (code, _) = svc.create_recovery().unwrap();
        let ro = ReadOnlyDir::new(&paths.app_data_dir);
        assert!(svc.confirm_recovery().is_err());
        assert!(!svc.status().has_recovery);
        ro.lift();
        svc.confirm_recovery().unwrap();
        assert!(
            keyslots::load(&paths.keys_path)
                .unwrap()
                .unwrap()
                .unlock_recovery(&code.to_string())
                .is_ok()
        );
    }

    #[test]
    fn passphrase_mode_locks_with_passphrase_required_and_unlocks() {
        let fx = Fixture::new("passphrase-mode");
        let mut first = fx.service();
        first.setup().unwrap();
        let status = first
            .setup_new(SetupMode::Passphrase, Some("a strong passphrase"))
            .unwrap();
        assert_eq!(status.state, "unlocked");
        drop(first); // the previous "process" exits, releasing the instance lock

        let mut second = fx.service_with(Arc::new(FakeStore::new()));
        second.setup().unwrap();
        let status = second.status();
        assert_eq!(status.state, "locked");
        assert_eq!(status.reason, Some("passphraseRequired"));
        assert!(status.has_passphrase);
        assert!(!status.has_keyring);

        let status = second
            .unlock(UnlockMethod::Passphrase, "a strong passphrase", false)
            .unwrap();
        assert_eq!(status.state, "unlocked");
    }

    #[test]
    fn a_wrong_secret_fails_and_leaves_the_state_unchanged() {
        let fx = Fixture::new("wrong-secret");
        let mut first = fx.service();
        first.setup().unwrap();
        first
            .setup_new(SetupMode::Passphrase, Some("correct one"))
            .unwrap();
        drop(first); // the previous "process" exits, releasing the instance lock

        let mut second = fx.service_with(Arc::new(FakeStore::new()));
        second.setup().unwrap();
        assert_eq!(second.status().state, "locked");

        let err = second
            .unlock(UnlockMethod::Passphrase, "wrong one", false)
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::AuthFailed);
        // Still locked, not unlocked, not some half-transitioned state.
        assert_eq!(second.status().state, "locked");
    }

    #[test]
    fn erase_removes_every_artifact_and_returns_needs_setup() {
        let fx = Fixture::new("erase");
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        svc.create_recovery().unwrap();

        let paths = fx.paths();
        assert!(
            paths.keys_path.exists(),
            "sanity: setup_new already wrote it"
        );
        fs::create_dir_all(&paths.vault_dir).unwrap();
        let log_file = paths.log_file.as_ref().unwrap();
        fs::write(log_file, b"log").unwrap();
        let rotated_log = {
            let mut p = log_file.as_os_str().to_owned();
            p.push(".1");
            PathBuf::from(p)
        };
        fs::write(&rotated_log, b"older log").unwrap();
        let legacy_dir = legacy_signal_cli_dir(&paths.app_data_dir);
        fs::create_dir_all(&legacy_dir).unwrap();
        fs::write(legacy_dir.join("data"), b"legacy").unwrap();

        let called = Arc::new(AtomicUsize::new(0));
        let called2 = called.clone();
        svc.add_on_erase(move || {
            called2.fetch_add(1, Ordering::SeqCst);
        });

        let (status, failures) = svc.erase_all("ERASE").unwrap();
        assert!(failures.is_empty(), "unexpected failures: {failures:?}");
        assert_eq!(status.state, "needsSetup");
        assert_eq!(called.load(Ordering::SeqCst), 1);
        assert!(!paths.keys_path.exists());
        assert!(!paths.vault_dir.exists());
        assert!(!legacy_dir.exists());
        assert!(!log_file.exists());
        assert!(
            !rotated_log.exists(),
            "the rotated .1 log must be removed too"
        );
    }

    #[test]
    fn erase_requires_the_exact_confirmation_string() {
        let fx = Fixture::new("erase-confirm");
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        let err = svc.erase_all("erase").unwrap_err();
        assert_eq!(err.kind, ErrorKind::Config);
        assert_eq!(svc.status().state, "unlocked");
    }

    #[test]
    fn migration_imports_verifies_and_deletes_the_legacy_dir() {
        let fx = Fixture::new("migration");
        let paths = fx.paths();
        let legacy_dir = legacy_signal_cli_dir(&paths.app_data_dir);
        fs::create_dir_all(legacy_dir.join("attachments")).unwrap();
        fs::create_dir_all(legacy_dir.join("data")).unwrap();
        fs::write(legacy_dir.join("data/account"), b"the account file").unwrap();
        fs::write(legacy_dir.join("attachments/one.jpg"), b"fake jpeg bytes").unwrap();

        let mut svc = fx.service();
        svc.setup().unwrap();
        let status = svc.setup_new(SetupMode::Keyring, None).unwrap();

        assert_eq!(status.state, "unlocked");
        assert!(
            !status.legacy_plaintext,
            "the legacy dir must be gone once migration succeeds"
        );
        // Only the allowlisted subtrees are removed, not necessarily the
        // (now-empty) legacy dir itself.
        assert!(!legacy_dir.join("data").exists());
        assert!(!legacy_dir.join("attachments").exists());

        // And it's really in the vault, not just deleted: a session started
        // fresh against the same paths restores it.
        let (vault, runtime_dir, _lock) = svc.vault_session_parts().unwrap();
        let restored = fx.base.path().join("migration-check");
        vault.restore(&restored, |_| true).unwrap();
        assert_eq!(
            fs::read(restored.join("data/account")).unwrap(),
            b"the account file"
        );
        assert_eq!(
            fs::read(restored.join("attachments/one.jpg")).unwrap(),
            b"fake jpeg bytes"
        );
        let _ = runtime_dir; // just proving it resolved
    }

    /// A keyring whose `get` can be held open, to look at the service while
    /// a (simulated) locked-wallet prompt is pending.
    struct GatedStore {
        inner: Arc<FakeStore>,
        gets: std::sync::atomic::AtomicUsize,
        entered: std::sync::Mutex<std::sync::mpsc::Sender<()>>,
        release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    }

    impl SecretStore for GatedStore {
        fn get(&self, account: &str) -> Result<Option<String>, Error> {
            self.gets.fetch_add(1, Ordering::SeqCst);
            let _ = self.entered.lock().unwrap().send(());
            let _ = self
                .release
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(10));
            self.inner.get(account)
        }
        fn set(&self, account: &str, value: &str) -> Result<(), Error> {
            self.inner.set(account, value)
        }
        fn delete(&self, account: &str) -> Result<(), Error> {
            self.inner.delete(account)
        }
    }

    #[test]
    fn a_silent_unlock_waits_on_the_keyring_without_holding_the_service_lock() {
        let fx = Fixture::new("silent-unlock-lock");
        let store = Arc::new(FakeStore::new());
        let mut first = fx.service_with(store.clone());
        first.setup().unwrap();
        first.setup_new(SetupMode::Keyring, None).unwrap();
        drop(first);

        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let gated = Arc::new(GatedStore {
            inner: store,
            gets: std::sync::atomic::AtomicUsize::new(0),
            entered: std::sync::Mutex::new(entered_tx),
            release: std::sync::Mutex::new(release_rx),
        });
        let runtime = fx.base.path().join("runtime");
        let mut second =
            StorageService::new(fx.paths(), gated.clone(), fake_runtime_resolver(runtime));
        second.setup().unwrap();
        // Starting up never waits on the keyring.
        assert_eq!(
            gated.gets.load(Ordering::SeqCst),
            0,
            "setup must leave the silent unlock to silent_unlock"
        );
        let shared = Arc::new(std::sync::Mutex::new(second));

        let worker = {
            let shared = shared.clone();
            std::thread::spawn(move || silent_unlock(&*shared))
        };
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the keyring read started");
        {
            // The prompt is still pending, and the service is free for everyone else.
            let guard = shared
                .try_lock()
                .expect("the service lock must not be held across the keyring read");
            assert!(guard.webcache_key().is_none());
            assert_eq!(guard.current_status().state, "locked");
        }
        release_tx.send(()).unwrap();
        worker.join().unwrap();
        assert_eq!(shared.lock().unwrap().current_status().state, "unlocked");
        assert_eq!(gated.gets.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_silent_unlock_that_finds_the_keyring_empty_stays_locked_with_its_reason() {
        let fx = Fixture::new("silent-unlock-empty");
        let mut first = fx.service_with(Arc::new(FakeStore::new()));
        first.setup().unwrap();
        first.setup_new(SetupMode::Keyring, None).unwrap();
        drop(first);

        let shared = std::sync::Mutex::new(fx.service_with(Arc::new(FakeStore::new())));
        shared.lock().unwrap().setup().unwrap();
        silent_unlock(&shared);
        let status = shared.lock().unwrap().current_status();
        assert_eq!(status.state, "locked");
        assert_eq!(status.reason, Some("keyringSecretMissing"));
    }

    #[test]
    fn session_parts_report_the_real_error_and_keep_the_lock_for_a_retry() {
        use std::sync::atomic::AtomicBool;
        let fx = Fixture::new("parts-ram-dir");
        let runtime = fx.base.path().join("runtime");
        let broken = Arc::new(AtomicBool::new(false));
        let resolver: RuntimeDirResolver = {
            let broken = broken.clone();
            Box::new(move || {
                if broken.load(Ordering::SeqCst) {
                    return Err(Error::new(ErrorKind::NoRamDir, "no RAM dir in this test"));
                }
                fs::create_dir_all(&runtime)
                    .map_err(|e| Error::new(ErrorKind::Internal, e.to_string()))?;
                Ok(runtime.clone())
            })
        };
        let mut svc = StorageService::new(fx.paths(), Arc::new(FakeStore::new()), resolver);
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();

        broken.store(true, Ordering::SeqCst);
        // Its own error, not "Unlock local storage" (storage is unlocked).
        assert_eq!(
            svc.vault_session_parts().err().unwrap().kind,
            ErrorKind::NoRamDir
        );

        // The failure did not consume the lock: the next call still gets it.
        broken.store(false, Ordering::SeqCst);
        assert!(svc.vault_session_parts().is_ok());
        // And now it has been handed over, once.
        assert_eq!(
            svc.vault_session_parts().err().unwrap().kind,
            ErrorKind::StorageLocked
        );
    }

    #[test]
    fn migration_is_skipped_when_the_external_override_is_set() {
        let fx = Fixture::new("migration-skip");
        let paths = fx.paths_with_override(true);
        let legacy_dir = legacy_signal_cli_dir(&paths.app_data_dir);
        fs::create_dir_all(legacy_dir.join("data")).unwrap();
        fs::write(legacy_dir.join("data/account"), b"left alone").unwrap();

        let mut svc = fx.service_with_override();
        svc.setup().unwrap();
        let status = svc.setup_new(SetupMode::Keyring, None).unwrap();

        assert_eq!(status.state, "unlocked");
        assert!(status.vault_disabled);
        assert!(
            legacy_dir.exists(),
            "migration must not touch it when the override is set"
        );
    }

    #[test]
    fn already_running_is_reported_without_touching_keys_json() {
        let fx = Fixture::new("already-running");
        let mut first = fx.service();
        first.setup().unwrap();

        let mut second = fx.service_with(Arc::new(FakeStore::new()));
        second.setup().unwrap(); // setup() itself never errors for AlreadyRunning: it's a state, not an Err
        assert_eq!(second.status().state, "unavailable");
        assert_eq!(second.status().reason, Some("alreadyRunning"));
    }

    #[test]
    fn no_ram_dir_surfaces_as_unavailable_during_migration() {
        let fx = Fixture::new("no-ram-dir");
        let paths = fx.paths();
        let legacy_dir = legacy_signal_cli_dir(&paths.app_data_dir);
        fs::create_dir_all(legacy_dir.join("data")).unwrap();
        fs::write(legacy_dir.join("data/account"), b"stuck").unwrap();

        let mut svc = fx.service_no_ram_dir();
        svc.setup().unwrap();
        let status = svc.setup_new(SetupMode::Keyring, None).unwrap();
        assert_eq!(status.state, "unavailable");
        assert_eq!(status.reason, Some("noRamDir"));
        assert!(
            legacy_dir.exists(),
            "nothing was deleted since migration never completed"
        );
    }

    #[test]
    fn a_migration_that_failed_is_done_again_at_the_next_start() {
        let fx = Fixture::new("migration-retry");
        let store = Arc::new(FakeStore::new());
        let paths = fx.paths();
        let legacy_dir = legacy_signal_cli_dir(&paths.app_data_dir);
        fs::create_dir_all(legacy_dir.join("data")).unwrap();
        fs::write(legacy_dir.join("data/account"), b"the account file").unwrap();

        // No RAM-backed folder, then one that cannot hold the check copy (a file is in its place).
        let mut first = StorageService::new(fx.paths(), store.clone(), always_no_ram_dir());
        first.setup().unwrap();
        assert_eq!(
            first.setup_new(SetupMode::Keyring, None).unwrap().state,
            "unavailable"
        );
        drop(first);
        let blocked = fx.base.path().join("not-a-folder");
        fs::write(&blocked, b"x").unwrap();
        let resolver: RuntimeDirResolver = Box::new(move || Ok(blocked.clone()));
        let mut second = StorageService::new(fx.paths(), store.clone(), resolver);
        second.setup().unwrap();
        second.status();
        assert!(
            legacy_dir.join("data/account").exists(),
            "nothing is deleted before it was checked"
        );
        drop(second);

        let mut third = fx.service_with(store);
        third.setup().unwrap();
        assert_eq!(third.status().state, "unlocked");
        assert!(
            !legacy_dir.join("data").exists(),
            "the unencrypted copy must not stay on disk for good"
        );
        let (vault, _runtime_dir, _lock) = third.vault_session_parts().unwrap();
        let restored = fx.base.path().join("migration-retry-check");
        vault.restore(&restored, |_| true).unwrap();
        assert_eq!(
            fs::read(restored.join("data/account")).unwrap(),
            b"the account file"
        );
    }

    /// Something at the vault's path that cannot be deleted as a folder: a plain file.
    fn block_vault_removal(svc: &mut StorageService<Arc<FakeStore>>, paths: &StoragePaths) {
        let vault_dir = paths.vault_dir.clone();
        svc.add_on_erase(move || {
            let _ = fs::remove_dir_all(&vault_dir);
            fs::write(&vault_dir, b"in the way").unwrap();
        });
    }

    #[test]
    fn sign_out_reports_what_it_could_not_delete() {
        let fx = Fixture::new("sign-out-failures");
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        block_vault_removal(&mut svc, &fx.paths());
        let (status, failures) = svc.sign_out().unwrap();
        assert!(status.restart_required);
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(failures[0].contains("vault"), "{failures:?}");
    }

    #[test]
    fn erase_with_the_keyring_gone_reports_no_failure_once_keys_json_is_deleted() {
        // "Start fresh" is offered exactly when the keyring is gone. What is left in it opens nothing any more.
        let fx = Fixture::new("erase-no-keyring");
        let store = Arc::new(FakeStore::new());
        let mut svc = fx.service_with(store.clone());
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        store.fail_with(ErrorKind::KeyringUnavailable);
        let (_, failures) = svc.erase_all("ERASE").unwrap();
        assert!(!fx.paths().keys_path.exists());
        assert!(failures.is_empty(), "{failures:?}");
    }

    #[test]
    fn webcache_key_only_while_unlocked() {
        let fx = Fixture::new("webcache-key");
        let mut svc = fx.service();
        assert!(svc.webcache_key().is_none());
        svc.setup().unwrap();
        assert!(svc.webcache_key().is_none());
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        assert!(svc.webcache_key().is_some());
    }

    #[test]
    fn remove_recovery_and_set_passphrase_update_the_flags() {
        let fx = Fixture::new("flags");
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        svc.create_recovery().unwrap();
        assert!(
            !svc.status().has_recovery,
            "staged only: nothing is written until confirmed"
        );
        svc.confirm_recovery().unwrap();
        assert!(svc.status().has_recovery);
        svc.remove_recovery().unwrap();
        assert!(!svc.status().has_recovery);

        svc.set_passphrase(Some("a passphrase")).unwrap();
        assert!(svc.status().has_passphrase);
        svc.set_passphrase(None).unwrap();
        assert!(!svc.status().has_passphrase);
    }

    #[test]
    fn erase_removes_the_keyring_entry_from_the_store() {
        let fx = Fixture::new("erase-keyring-entry");
        let store = Arc::new(FakeStore::new());
        let mut svc = fx.service_with(store.clone());
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        assert_eq!(store.account_count(), 1);
        svc.erase_all("ERASE").unwrap();
        assert_eq!(store.account_count(), 0);
    }

    #[test]
    fn enroll_keyring_deletes_the_superseded_entry_once_saved() {
        let fx = Fixture::new("enroll-cleanup");
        let store = Arc::new(FakeStore::new());
        let mut svc = fx.service_with(store.clone());
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        assert_eq!(store.account_count(), 1);
        svc.enroll_keyring().unwrap();
        assert_eq!(
            store.account_count(),
            1,
            "the superseded account is deleted, not just orphaned"
        );
        svc.enroll_keyring().unwrap();
        assert_eq!(store.account_count(), 1);
    }

    #[test]
    fn erase_moves_to_an_erased_state_that_requires_a_restart() {
        let fx = Fixture::new("erase-latch");
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();

        let (status, _failures) = svc.erase_all("ERASE").unwrap();
        assert_eq!(status.state, "needsSetup");
        assert!(status.restart_required);
        // `status` itself never refuses, and keeps reporting the latch.
        assert_eq!(svc.status().state, "needsSetup");
        assert!(svc.status().restart_required);

        // Every other command refuses now.
        assert_eq!(
            svc.setup_new(SetupMode::Keyring, None).unwrap_err().kind,
            ErrorKind::Config
        );
        assert_eq!(
            svc.unlock(UnlockMethod::Passphrase, "x", false)
                .unwrap_err()
                .kind,
            ErrorKind::Config
        );
        assert_eq!(svc.create_recovery().unwrap_err().kind, ErrorKind::Config);
        assert_eq!(svc.remove_recovery().unwrap_err().kind, ErrorKind::Config);
        assert_eq!(
            svc.set_passphrase(Some("x")).unwrap_err().kind,
            ErrorKind::Config
        );
        assert_eq!(svc.enroll_keyring().unwrap_err().kind, ErrorKind::Config);
        assert_eq!(svc.erase_all("ERASE").unwrap_err().kind, ErrorKind::Config);
    }

    #[test]
    fn sign_out_keeps_keys_json_and_the_keyring_entry_but_wipes_the_vault() {
        let fx = Fixture::new("sign-out");
        let store = Arc::new(FakeStore::new());
        let mut svc = fx.service_with(store.clone());
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();

        let paths = fx.paths();
        fs::create_dir_all(&paths.vault_dir).unwrap();
        fs::write(paths.vault_dir.join("manifest"), b"fake manifest").unwrap();
        let runtime_dir = fx.base.path().join("runtime");
        fs::create_dir_all(&runtime_dir).unwrap();
        fs::write(runtime_dir.join("data"), b"live signal-cli data").unwrap();
        let log_file = paths.log_file.as_ref().unwrap();
        fs::write(log_file, b"log").unwrap();
        let rotated_log = {
            let mut p = log_file.as_os_str().to_owned();
            p.push(".1");
            PathBuf::from(p)
        };
        fs::write(&rotated_log, b"older log").unwrap();

        let called = Arc::new(AtomicUsize::new(0));
        let called2 = called.clone();
        svc.add_on_erase(move || {
            called2.fetch_add(1, Ordering::SeqCst);
        });

        let (status, failures) = svc.sign_out().unwrap();
        assert!(failures.is_empty(), "{failures:?}");
        assert_eq!(status.state, "needsSetup");
        assert!(status.restart_required);
        assert_eq!(
            called.load(Ordering::SeqCst),
            1,
            "the stop-signal-cli/discard hook must run, like erase_all's"
        );

        assert!(
            paths.keys_path.exists(),
            "keys.json must survive a sign-out"
        );
        assert_eq!(
            store.account_count(),
            1,
            "the keyring entry must survive a sign-out"
        );
        assert!(
            !paths.vault_dir.exists(),
            "the vault (manifests and blobs) must be wiped"
        );
        assert!(!runtime_dir.exists(), "the runtime dir must be wiped");
        assert!(
            !log_file.exists(),
            "the log must be wiped on sign-out too, not just erase"
        );
        assert!(
            !rotated_log.exists(),
            "the rotated .1 log must be wiped too"
        );
    }

    #[test]
    fn sign_out_latches_a_restart_required_state_that_refuses_every_other_command() {
        let fx = Fixture::new("sign-out-latch");
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();

        svc.sign_out().unwrap();
        assert!(svc.status().restart_required);

        assert_eq!(
            svc.unlock(UnlockMethod::Passphrase, "x", false)
                .unwrap_err()
                .kind,
            ErrorKind::Config
        );
        assert_eq!(svc.create_recovery().unwrap_err().kind, ErrorKind::Config);
        assert_eq!(
            svc.set_passphrase(Some("x")).unwrap_err().kind,
            ErrorKind::Config
        );
        assert_eq!(svc.erase_all("ERASE").unwrap_err().kind, ErrorKind::Config);
        assert_eq!(svc.sign_out().unwrap_err().kind, ErrorKind::Config);
    }

    #[test]
    fn an_installed_binary_survives_two_unlocks_and_the_account_data_stays_restorable() {
        // Reproduces the real data-loss bug this task fixes: before it,
        // `signal_cli_install.rs` installed a downloaded binary at the exact
        // path (`<app data>/signal-cli/<version>/signal-cli`) that
        // `legacy_signal_cli_dir` treated as a legacy plaintext signal-cli
        // data dir. Every unlock synced the binary into the vault,
        // garbage-collected the real account data's now-unreferenced blobs,
        // and deleted the "legacy dir" — taking the just-installed binary
        // with it. Net effect: the account was lost and the binary had to
        // be re-downloaded, every single launch.
        let fx = Fixture::new("regression-binary-survives-unlock");
        let paths = fx.paths();

        // An installed signal-cli binary, at its real (post-fix) location
        // under `bin/` — a sibling of, not inside, `<app data>/signal-cli/`.
        let installed_binary =
            crate::signal_cli_install::install_dir(&paths.app_data_dir, "0.14.8")
                .join("signal-cli");
        fs::create_dir_all(installed_binary.parent().unwrap()).unwrap();
        fs::write(&installed_binary, vec![0xABu8; 4096]).unwrap(); // stands in for the real ~370 MB binary

        let store = Arc::new(FakeStore::new());

        // ---- First "launch": set up storage, build a vault session, and
        // have "signal-cli" write some real account data into the runtime
        // dir, then shut down (final sync, then wipe). ----
        let mut first = fx.service_with(store.clone());
        first.setup().unwrap();
        first.setup_new(SetupMode::Keyring, None).unwrap();
        assert!(
            installed_binary.exists(),
            "sanity: setup must not touch the installed binary"
        );

        let (vault, runtime_dir, lock) = first.vault_session_parts().unwrap();
        let session = crate::vault::VaultSession::start(vault, runtime_dir, lock).unwrap();
        fs::create_dir_all(session.runtime_dir().join("data")).unwrap();
        fs::write(
            session.runtime_dir().join("data/account"),
            b"the account file",
        )
        .unwrap();
        session.shutdown().unwrap();

        assert!(
            installed_binary.exists(),
            "the installed binary must survive the first unlock/session"
        );
        drop(first); // the "process" exits, releasing the instance lock

        // ---- Second "launch": a brand new process, same app data dir,
        // same keyring secret — unlocking (and building a vault session)
        // a second time. ----
        let mut second = fx.service_with(store);
        second.setup().unwrap();
        assert_eq!(second.status().state, "unlocked");
        assert!(
            installed_binary.exists(),
            "the installed binary must survive the second unlock too"
        );

        let (vault2, runtime_dir2, lock2) = second.vault_session_parts().unwrap();
        let session2 = crate::vault::VaultSession::start(vault2, runtime_dir2, lock2).unwrap();
        assert_eq!(
            fs::read(session2.runtime_dir().join("data/account")).unwrap(),
            b"the account file",
            "the account data must still be restorable after two unlocks"
        );
        assert!(
            installed_binary.exists(),
            "restoring the second session must not touch the installed binary either"
        );
    }

    #[test]
    fn sign_out_keeps_the_installed_signal_cli_binary() {
        let fx = Fixture::new("sign-out-bin-dir");
        let paths = fx.paths();
        let bin = bin_dir(&paths.app_data_dir);
        let installed_binary = bin.join("signal-cli/0.14.8/signal-cli");
        fs::create_dir_all(installed_binary.parent().unwrap()).unwrap();
        fs::write(&installed_binary, b"installed binary").unwrap();

        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();

        svc.sign_out().unwrap();
        assert!(
            installed_binary.exists(),
            "sign-out must not remove the installed signal-cli binary"
        );
    }

    fn service_with_config(fx: &Fixture, config: PathBuf) -> StorageService<Arc<FakeStore>> {
        let runtime = fx.base.path().join("runtime");
        StorageService::new(
            fx.paths().with_config_dir(config),
            Arc::new(FakeStore::new()),
            fake_runtime_resolver(runtime),
        )
    }

    #[test]
    fn erase_removes_the_config_folder() {
        let fx = Fixture::new("erase-config-dir");
        let config = fx.base.path().join("xdg/snowdrop");
        fs::create_dir_all(config.join("themes")).unwrap();
        fs::write(config.join("config.json"), b"{}").unwrap();
        fs::write(config.join("themes/t.json"), b"{}").unwrap();
        fs::write(config.join("custom.css"), b"a{}").unwrap();

        let mut svc = service_with_config(&fx, config.clone());
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();

        let (_, failures) = svc.erase_all("ERASE").unwrap();
        assert!(failures.is_empty(), "{failures:?}");
        assert!(
            !config.exists(),
            "erase must remove Snowdrop's config folder"
        );
    }

    #[cfg(unix)]
    #[test]
    fn erase_unlinks_a_symlinked_config_folder_and_keeps_the_dotfiles_target() {
        let fx = Fixture::new("erase-config-symlink");
        let dots = fx.base.path().join("dotfiles/snowdrop");
        fs::create_dir_all(dots.join("themes")).unwrap();
        fs::write(dots.join("config.json"), b"{}").unwrap();
        fs::write(dots.join("themes/t.json"), b"{}").unwrap();
        let config = fx.base.path().join("xdg/snowdrop");
        fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&dots, &config).unwrap();

        let mut svc = service_with_config(&fx, config.clone());
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();

        svc.erase_all("ERASE").unwrap();
        assert!(fs::symlink_metadata(&config).is_err(), "the link goes");
        assert!(
            dots.join("config.json").exists(),
            "the target in the dotfiles stays"
        );
        assert!(dots.join("themes/t.json").exists());
    }

    #[test]
    fn sign_out_keeps_the_config_folder() {
        let fx = Fixture::new("sign-out-config-dir");
        let config = fx.base.path().join("xdg/snowdrop");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("config.json"), b"{}").unwrap();

        let mut svc = service_with_config(&fx, config.clone());
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();

        svc.sign_out().unwrap();
        assert!(
            config.join("config.json").exists(),
            "sign-out keeps the config, as it keeps settings"
        );
    }

    #[test]
    fn erase_removes_the_installed_signal_cli_binary() {
        let fx = Fixture::new("erase-bin-dir");
        let paths = fx.paths();
        let bin = bin_dir(&paths.app_data_dir);
        let installed_binary = bin.join("signal-cli/0.14.8/signal-cli");
        fs::create_dir_all(installed_binary.parent().unwrap()).unwrap();
        fs::write(&installed_binary, b"installed binary").unwrap();

        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();

        svc.erase_all("ERASE").unwrap();
        assert!(
            !bin.exists(),
            "erase must remove the installed signal-cli binary along with everything else it manages"
        );
    }

    #[test]
    fn legacy_detection_requires_a_data_subdirectory() {
        let fx = Fixture::new("legacy-detection-needs-data-dir");
        let paths = fx.paths();
        let legacy_dir = legacy_signal_cli_dir(&paths.app_data_dir);
        // Exactly what `signal_cli_install.rs` used to put at this same path
        // before it moved installs under `bin/`: a version directory with a
        // `signal-cli` executable inside, no `data/` anywhere.
        fs::create_dir_all(legacy_dir.join("0.14.8")).unwrap();
        fs::write(legacy_dir.join("0.14.8/signal-cli"), vec![0u8; 1024]).unwrap();

        let mut svc = fx.service();
        svc.setup().unwrap();
        assert!(
            !svc.status().legacy_plaintext,
            "a directory with no data/ subdirectory must never be treated as legacy signal-cli data"
        );

        let status = svc.setup_new(SetupMode::Keyring, None).unwrap();
        assert_eq!(status.state, "unlocked");
        assert!(
            legacy_dir.join("0.14.8/signal-cli").exists(),
            "the installed binary must survive unlock untouched"
        );
        assert!(!svc.status().legacy_plaintext);
    }

    #[test]
    fn migration_is_skipped_when_the_vault_already_has_a_manifest() {
        let fx = Fixture::new("migration-existing-manifest");
        let paths = fx.paths();
        let legacy_dir = legacy_signal_cli_dir(&paths.app_data_dir);
        fs::create_dir_all(legacy_dir.join("data")).unwrap();
        fs::write(legacy_dir.join("data/account"), b"should never be imported").unwrap();

        // A vault that already has a manifest — as if an account had
        // already been linked and synced through Snowdrop.
        fs::create_dir_all(&paths.vault_dir).unwrap();
        fs::write(
            paths.vault_dir.join("manifest"),
            b"an existing sealed manifest",
        )
        .unwrap();

        let mut svc = fx.service();
        svc.setup().unwrap();
        let status = svc.setup_new(SetupMode::Keyring, None).unwrap();

        assert_eq!(status.state, "unlocked");
        assert!(
            legacy_dir.join("data/account").exists(),
            "the legacy dir must be left untouched when the vault already has a manifest"
        );
        assert_eq!(
            fs::read(paths.vault_dir.join("manifest")).unwrap(),
            b"an existing sealed manifest",
            "the existing manifest must not be overwritten by the skipped migration"
        );
    }

    #[test]
    fn migration_still_runs_when_the_vault_only_has_its_empty_first_generation() {
        let fx = Fixture::new("migration-genesis-only");
        let store = Arc::new(FakeStore::new());
        let mut first = fx.service_with(store.clone());
        first.setup().unwrap();
        first.setup_new(SetupMode::Keyring, None).unwrap();
        // Connecting once creates the vault, with its empty generation 0.
        first.vault_session_parts().unwrap();
        let paths = fx.paths();
        assert!(paths.vault_dir.join("manifest").exists());
        drop(first);

        let legacy_dir = legacy_signal_cli_dir(&paths.app_data_dir);
        fs::create_dir_all(legacy_dir.join("data")).unwrap();
        fs::write(legacy_dir.join("data/account"), b"the account file").unwrap();

        let mut second = fx.service_with(store);
        second.setup().unwrap();
        assert_eq!(second.status().state, "unlocked");
        assert!(
            !legacy_dir.join("data").exists(),
            "an empty first generation is not a linked account: the legacy data is migrated"
        );
        let (vault, _runtime_dir, _lock) = second.vault_session_parts().unwrap();
        let restored = fx.base.path().join("migration-genesis-check");
        vault.restore(&restored, |_| true).unwrap();
        assert_eq!(
            fs::read(restored.join("data/account")).unwrap(),
            b"the account file"
        );
    }

    /// Makes the app data dir read-only (so `keys.json` can't be rewritten)
    /// until dropped, which also lets the temp dir be cleaned up.
    #[cfg(unix)]
    struct ReadOnlyDir(PathBuf);

    #[cfg(unix)]
    impl ReadOnlyDir {
        fn new(dir: &Path) -> Self {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o500)).unwrap();
            Self(dir.to_path_buf())
        }

        fn lift(&self) {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700)).unwrap();
        }
    }

    #[cfg(unix)]
    impl Drop for ReadOnlyDir {
        fn drop(&mut self) {
            self.lift();
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_keys_json_save_leaves_the_status_and_the_next_save_unchanged() {
        let fx = Fixture::new("failed-keys-save");
        let paths = fx.paths();
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Passphrase, Some("old-passphrase-1"))
            .unwrap();
        let before = svc.status();
        let on_disk = fs::read(&paths.keys_path).unwrap();

        let ro = ReadOnlyDir::new(&paths.app_data_dir);
        assert!(svc.set_passphrase(Some("new-passphrase-2")).is_err());
        svc.create_recovery().unwrap();
        assert!(svc.confirm_recovery().is_err());
        assert!(svc.enroll_keyring().is_err());
        assert!(svc.set_passphrase(None).is_err());
        let after = svc.status();
        assert_eq!(
            (after.has_passphrase, after.has_recovery, after.has_keyring),
            (
                before.has_passphrase,
                before.has_recovery,
                before.has_keyring
            )
        );
        assert!(!after.has_recovery && !after.has_keyring && after.has_passphrase);
        ro.lift();

        // An unrelated change that does save must not carry the failed ones along.
        svc.create_recovery().unwrap();
        svc.confirm_recovery().unwrap();
        let locked = keyslots::load(&paths.keys_path).unwrap().unwrap();
        assert!(
            locked.unlock_passphrase("old-passphrase-1").is_ok(),
            "the old passphrase still unlocks"
        );
        assert!(
            locked.unlock_passphrase("new-passphrase-2").is_err(),
            "the failed new passphrase was never persisted"
        );
        assert!(!locked.has_keyring());
        assert_ne!(fs::read(&paths.keys_path).unwrap(), on_disk);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_remove_recovery_save_keeps_the_recovery_slot() {
        let fx = Fixture::new("failed-remove-recovery");
        let paths = fx.paths();
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Keyring, None).unwrap();
        svc.create_recovery().unwrap();
        svc.confirm_recovery().unwrap();

        let ro = ReadOnlyDir::new(&paths.app_data_dir);
        assert!(svc.remove_recovery().is_err());
        assert!(svc.status().has_recovery, "still on disk, so still shown");
        ro.lift();
        svc.enroll_keyring().unwrap();
        assert!(
            keyslots::load(&paths.keys_path)
                .unwrap()
                .unwrap()
                .has_recovery()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_remember_save_does_not_claim_a_keyring_slot() {
        let fx = Fixture::new("failed-remember");
        let store = Arc::new(FakeStore::new());
        let paths = fx.paths();
        let mut first = fx.service_with(store);
        first.setup().unwrap();
        first
            .setup_new(SetupMode::Passphrase, Some("a passphrase"))
            .unwrap();
        drop(first);

        let mut second = fx.service();
        second.setup().unwrap();
        assert_eq!(second.status().state, "locked");
        let ro = ReadOnlyDir::new(&paths.app_data_dir);
        let status = second
            .unlock(UnlockMethod::Passphrase, "a passphrase", true)
            .unwrap();
        assert_eq!(status.state, "unlocked");
        assert!(!status.has_keyring, "the keyring slot was never saved");
        ro.lift();
        second.create_recovery().unwrap();
        second.confirm_recovery().unwrap();
        assert!(
            !keyslots::load(&paths.keys_path)
                .unwrap()
                .unwrap()
                .has_keyring()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_keyring_enrolment_save_deletes_the_new_keyring_entry() {
        let fx = Fixture::new("failed-enrol-orphan");
        let store = Arc::new(FakeStore::new());
        let paths = fx.paths();
        let mut svc = fx.service_with(store.clone());
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Passphrase, Some("old-passphrase-1"))
            .unwrap();
        assert_eq!(store.account_count(), 0);

        let ro = ReadOnlyDir::new(&paths.app_data_dir);
        for _ in 0..3 {
            assert!(svc.enroll_keyring().is_err());
        }
        ro.lift();
        assert_eq!(store.account_count(), 0, "no keyring secret is left behind");
        // And a later enrolment that saves keeps exactly its own entry.
        svc.enroll_keyring().unwrap();
        assert_eq!(store.account_count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_remember_save_deletes_the_new_keyring_entry() {
        let fx = Fixture::new("failed-remember-orphan");
        let store = Arc::new(FakeStore::new());
        let paths = fx.paths();
        let mut first = fx.service_with(store.clone());
        first.setup().unwrap();
        first
            .setup_new(SetupMode::Passphrase, Some("a passphrase"))
            .unwrap();
        drop(first);

        let mut second = fx.service_with(store.clone());
        second.setup().unwrap();
        let ro = ReadOnlyDir::new(&paths.app_data_dir);
        second
            .unlock(UnlockMethod::Passphrase, "a passphrase", true)
            .unwrap();
        ro.lift();
        assert_eq!(store.account_count(), 0);
    }

    #[test]
    fn sign_out_requires_being_unlocked() {
        let fx = Fixture::new("sign-out-requires-unlocked");
        let mut svc = fx.service();
        svc.setup().unwrap();
        assert_eq!(svc.status().state, "needsSetup");
        let err = svc.sign_out().unwrap_err();
        assert_eq!(err.kind, ErrorKind::Config);
    }

    #[test]
    fn a_new_empty_vault_works_after_signing_out_and_restarting() {
        let fx = Fixture::new("sign-out-fresh-vault");
        let store = Arc::new(FakeStore::new());

        let mut first = fx.service_with(store.clone());
        first.setup().unwrap();
        first.setup_new(SetupMode::Keyring, None).unwrap();
        let paths = fx.paths();
        fs::create_dir_all(&paths.vault_dir).unwrap();
        fs::write(paths.vault_dir.join("manifest"), b"old vault data").unwrap();
        first.sign_out().unwrap();
        drop(first); // the previous "process" exits, releasing the instance lock

        // A brand new `StorageService`, same paths, same (still-populated)
        // keyring: simulates relaunching the app after signing out.
        let mut second = fx.service_with(store);
        second.setup().unwrap();
        let status = second.status();
        assert_eq!(
            status.state, "unlocked",
            "keys.json survived, so the same keyring unlocks it again"
        );
        assert!(!status.restart_required);

        let (vault, _runtime_dir, _lock) = second.vault_session_parts().unwrap();
        let report = vault
            .restore(&fx.base.path().join("restore-check"), |_| true)
            .unwrap();
        assert_eq!(
            report.restored, 0,
            "the new vault must come up empty, not carry over the old manifest"
        );
    }

    #[test]
    fn last_unlock_method_is_refused_for_passphrase_only_and_recovery_plus_passphrase() {
        // Passphrase-only: it's the one and only slot.
        let fx = Fixture::new("last-slot-passphrase-only");
        let mut svc = fx.service();
        svc.setup().unwrap();
        svc.setup_new(SetupMode::Passphrase, Some("the only way in"))
            .unwrap();
        let err = svc.set_passphrase(None).unwrap_err();
        assert_eq!(err.kind, ErrorKind::LastUnlockMethod);
        assert!(svc.status().has_passphrase);

        // Recovery-plus-passphrase: removing one is fine (the other
        // remains); removing the one left after that is refused.
        let fx2 = Fixture::new("last-slot-recovery-plus-passphrase");
        let mut svc2 = fx2.service();
        svc2.setup().unwrap();
        svc2.setup_new(SetupMode::Passphrase, Some("a passphrase"))
            .unwrap();
        svc2.create_recovery().unwrap();
        svc2.confirm_recovery().unwrap();
        svc2.remove_recovery().unwrap();
        assert!(!svc2.status().has_recovery);
        assert!(svc2.status().has_passphrase);
        let err = svc2.set_passphrase(None).unwrap_err();
        assert_eq!(err.kind, ErrorKind::LastUnlockMethod);
        assert!(svc2.status().has_passphrase);
    }
}
