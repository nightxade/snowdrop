//! Glue between the signal-cli vault (`vault::VaultSession`) and the
//! signal-cli process lifecycle (`service::Service`): where to spawn
//! signal-cli's `--config` dir, when to sync, how a `getAttachment` request
//! hydrates media on demand, and the stop-then-sync shutdown and
//! discard-on-erase orderings (docs/agents/ENCRYPTION.md, "signal-cli vault").
//!
//! Kept separate from `service.rs` and `storage.rs` so neither has to know
//! the other's shape: this module reaches `storage::StorageService` only
//! through two small closures the caller provides ([`IsUnlocked`],
//! [`TakeSessionParts`]), so it never depends on `StorageService`'s
//! `SecretStore` type parameter, and is testable with closures over plain
//! fixtures instead of a real keyring (see this module's tests).
//!
//! One [`VaultBridge`] lives for the app's lifetime. It owns at most one
//! [`VaultSession`] — `storage::StorageService::vault_session_parts` only
//! ever hands over its instance lock once, so this is the one place in the
//! app allowed to call it (task 4b's contract with task 4). Reconnects and
//! respawns reuse whatever session was already built.

use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, interval, sleep};

use crate::error::{Error, ErrorKind};
use crate::storage::VaultSessionParts;
use crate::vault::{DEFAULT_MEDIA_BUDGET_BYTES, DEFAULT_MEDIA_IDLE, SessionHandle, VaultSession};

/// Cheap, non-mutating check of whether storage is `Unlocked` right now
/// (in practice `StorageService::webcache_key().is_some()`), used before
/// trying to build a session so a `connect` while `Locked`/`NeedsSetup`
/// fails fast with [`ErrorKind::StorageLocked`] instead of some confusing
/// lock or I/O error further down.
pub type IsUnlocked = Box<dyn Fn() -> bool + Send + Sync>;

/// Takes the vault/runtime-dir/lock triple (in practice
/// `StorageService::vault_session_parts`): an error when storage isn't
/// `Unlocked` or the parts can't be built, and `StorageLocked` once the lock
/// has been handed over. The bridge keeps what it takes (see
/// `Inner::pending_parts`), so it asks once per session that starts.
pub type TakeSessionParts = Box<dyn Fn() -> Result<VaultSessionParts, Error> + Send + Sync>;

/// How long a sync debounces after the last trigger (docs/agents/ENCRYPTION.md,
/// "When to sync").
const DEBOUNCE: Duration = Duration::from_secs(2);
/// The periodic fallback while dirty — covers a sync that failed and is
/// waiting to be retried, or a trigger that never got a quiet moment.
const PERIODIC: Duration = Duration::from_secs(60);
/// Longest [`VaultBridge::shutdown`] waits for the final sync before giving
/// up on it (docs/agents/ENCRYPTION.md: "Keep exit bounded").
const SHUTDOWN_BUDGET: Duration = Duration::from_secs(10);

/// The methods a successful `signal_cli_request` should mark the vault dirty
/// for (docs/agents/ENCRYPTION.md, "When to sync"): any `send*` except `sendTyping`,
/// plus every other call that writes signal-cli state: groups and contacts
/// (`updateGroup`, `updateContact`, `quitGroup`, `block`, `unblock`),
/// `remoteDelete`, the profile (`updateProfile`, and `getAvatar`, which
/// refreshes a stale one), safety numbers (`trust`), the phone-synced privacy
/// settings (`updateConfiguration`), stickers (`registerHistoryStickerPack`,
/// `installKnownStickerPack`), `requestAttachmentBackfill`, `deleteAttachments`
/// (it removes attachment files, which the next sync must drop from the vault)
/// and `finishLink`.
/// Receipts and the contacts-sync request advance session state like any
/// other send, so they count; typing indicators are frequent and the one send
/// that is worth skipping, since each sync is a pass over every changed
/// database. A test classifies every allow-listed method, so a new one has to
/// be put on one side.
pub fn triggers_sync(method: &str) -> bool {
    (method.starts_with("send") && method != "sendTyping")
        || matches!(
            method,
            "updateGroup"
                | "updateContact"
                | "finishLink"
                | "remoteDelete"
                | "block"
                | "unblock"
                | "quitGroup"
                | "updateProfile"
                | "trust"
                | "updateConfiguration"
                | "registerHistoryStickerPack"
                | "installKnownStickerPack"
                | "requestAttachmentBackfill"
                | "deleteAttachments"
                | "getAvatar"
        )
}

/// Maps a `getAttachment` request's `id` param to the manifest relpath
/// signal-cli itself would use (`AttachmentStore.sanitizeId` in
/// AsamK/signal-cli: every character outside `[A-Za-z0-9_.-]` becomes `_`).
/// This can't escape `attachments/`: the result never contains a `/`, so no
/// path component of it can ever be `..`. [`VaultSession::ensure_media`]
/// still runs its own `validate_relpath` underneath, as defense in depth.
fn attachment_relpath(id: &str) -> String {
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("attachments/{safe}")
}

struct Inner {
    disabled: bool,
    is_unlocked: IsUnlocked,
    take_session_parts: TakeSessionParts,
    /// Held only long enough to clone or take the handle out; never across
    /// a sync, an eviction or a hydration (see [`SessionHandle`]).
    session: Mutex<Option<SessionHandle>>,
    /// The parts a session start failed with, kept (instance lock included)
    /// so the next attempt can use them: the lock is only ever handed over
    /// once, and a failed start must not lose it.
    pending_parts: Mutex<Option<VaultSessionParts>>,
    /// Set once, by [`VaultBridge::discard`]: no sync may run again, even
    /// one already mid-flight when it finds the session gone.
    erased: AtomicBool,
    /// Set while snowdrop-daemon is the backend: the periodic pass runs whether or not anything marked it dirty.
    continuous: AtomicBool,
    /// Incremented every time [`VaultBridge::sync_once`] actually touches a
    /// session (disabled/no-session/erased calls don't count) — test-only
    /// instrumentation for the debouncer's "coalesces a burst" behaviour,
    /// which is otherwise unobservable from outside this module.
    #[cfg(test)]
    sync_attempts: AtomicUsize,
}

pub struct VaultBridge {
    inner: Inner,
    trigger_tx: mpsc::UnboundedSender<()>,
}

impl VaultBridge {
    /// Builds a bridge. The caller drives [`run_sync_loop`] on the returned
    /// receiver — the app spawns it once at start; tests
    /// spawn it per test, or skip it entirely for a bridge nothing will ever
    /// mark dirty (e.g. [`VaultBridge::disabled`]).
    pub fn new(
        disabled: bool,
        is_unlocked: IsUnlocked,
        take_session_parts: TakeSessionParts,
    ) -> (Arc<Self>, mpsc::UnboundedReceiver<()>) {
        let (trigger_tx, rx) = mpsc::unbounded_channel();
        let bridge = Arc::new(Self {
            inner: Inner {
                disabled,
                is_unlocked,
                take_session_parts,
                session: Mutex::new(None),
                pending_parts: Mutex::new(None),
                erased: AtomicBool::new(false),
                continuous: AtomicBool::new(false),
                #[cfg(test)]
                sync_attempts: AtomicUsize::new(0),
            },
            trigger_tx,
        });
        (bridge, rx)
    }

    /// A bridge that never builds a session: the data override or an
    /// external daemon (docs/agents/ENCRYPTION.md, "Not covered") — every method
    /// here is a cheap pass-through/no-op, and no background task is needed.
    pub fn disabled() -> Arc<Self> {
        Self::new(
            true,
            Box::new(|| false),
            Box::new(|| {
                Err(Error::new(
                    ErrorKind::StorageLocked,
                    "Local storage isn't in use.",
                ))
            }),
        )
        .0
    }

    /// The signal-cli `--config` directory for a managed child: the vault's
    /// RAM-backed runtime dir once storage is unlocked and the vault
    /// applies, or `fallback` unchanged when the vault is disabled (today's
    /// behaviour). Only ever builds a session the first time this succeeds,
    /// for the life of the process; every later call (a reconnect, a respawn
    /// after a crash) reuses it.
    pub fn spawn_config_dir(&self, fallback: &Path) -> Result<PathBuf, Error> {
        if self.inner.disabled {
            return Ok(fallback.to_path_buf());
        }
        if let Some(dir) = self.cached_runtime_dir() {
            return Ok(dir);
        }
        if self.inner.erased.load(Ordering::SeqCst) {
            return Err(Error::new(
                ErrorKind::Internal,
                "Local storage was erased; restart Snowdrop to connect again.",
            ));
        }
        if !(self.inner.is_unlocked)() {
            return Err(Error::new(
                ErrorKind::StorageLocked,
                "Unlock local storage before connecting.",
            ));
        }
        // Parts a failed start left behind come first; only then ask storage.
        let pending = self
            .inner
            .pending_parts
            .lock()
            .expect("vault pending parts lock")
            .take();
        let (vault, runtime_dir, lock) = match pending {
            Some(parts) => parts,
            None => (self.inner.take_session_parts)()?,
        };
        match VaultSession::start_or_return(vault, runtime_dir, lock) {
            Ok(session) => {
                let dir = session.runtime_dir().to_path_buf();
                *self.inner.session.lock().expect("vault session lock") =
                    Some(session.into_handle());
                Ok(dir)
            }
            Err((error, parts)) => {
                // Keep the lock: a retry starts again from these.
                *self
                    .inner
                    .pending_parts
                    .lock()
                    .expect("vault pending parts lock") = Some(*parts);
                Err(error)
            }
        }
    }

    /// Whether signal-cli's data lives in the vault's runtime dir (the vault
    /// isn't switched off by an external data-dir override).
    pub fn is_enabled(&self) -> bool {
        !self.inner.disabled
    }

    /// Whether a managed child could be spawned right now without asking the
    /// user for anything: the vault is disabled, or its session is already
    /// built, or storage is unlocked. `false` once erased. Used only to decide
    /// whether to pre-spawn (`Service::prespawn`); it never builds a session.
    pub fn ready_to_spawn(&self) -> bool {
        if self.inner.disabled {
            return true;
        }
        if self.inner.erased.load(Ordering::SeqCst) {
            return false;
        }
        self.cached_runtime_dir().is_some() || (self.inner.is_unlocked)()
    }

    /// The restored runtime dir, once there is one.
    pub(crate) fn cached_runtime_dir(&self) -> Option<PathBuf> {
        self.inner
            .session
            .lock()
            .expect("vault session lock")
            .as_ref()
            .map(|s| s.runtime_dir().to_path_buf())
    }

    /// A handle on the current session, if there is one. The session mutex is
    /// released before this returns, so what the caller then does with the
    /// handle never blocks anyone else's `current_session`.
    fn current_session(&self) -> Option<SessionHandle> {
        self.inner
            .session
            .lock()
            .expect("vault session lock")
            .clone()
    }

    /// Marks the vault dirty: [`run_sync_loop`] syncs within [`DEBOUNCE`] of
    /// the last trigger, or sooner if it's already mid-debounce. Cheap and
    /// safe to call even when disabled or no session exists yet — there's
    /// simply nothing for the loop to do once it wakes.
    pub fn trigger(&self) {
        let _ = self.trigger_tx.send(());
    }

    /// Whether the periodic pass runs without a trigger. On while snowdrop-daemon is the backend: it writes with
    /// no request from the UI behind it, and a sync that finds nothing changed only reads file times.
    pub fn set_continuous(&self, on: bool) {
        self.inner.continuous.store(on, Ordering::SeqCst);
    }

    /// Syncs now, and commits nothing unless every file could be copied: for a change that only makes sense whole
    /// (handing the account over between signal-cli and snowdrop-daemon). A no-op without a session.
    pub fn commit_now(&self) -> Result<(), Error> {
        if self.inner.disabled || self.inner.erased.load(Ordering::SeqCst) {
            return Ok(());
        }
        let Some(session) = self.current_session() else {
            return Ok(());
        };
        session.sync_whole()
    }

    /// Hydrates `attachments/<sanitized id>` into the runtime dir before a
    /// `getAttachment` request reaches signal-cli (docs/agents/ENCRYPTION.md,
    /// "Attachment budget"). A no-op when disabled or no session has been
    /// built yet — signal-cli then reports the file missing itself, same as
    /// it would with no vault at all.
    pub fn ensure_attachment(&self, id: &str) -> Result<(), Error> {
        if self.inner.disabled {
            return Ok(());
        }
        let relpath = attachment_relpath(id);
        let Some(session) = self.current_session() else {
            return Ok(());
        };
        session.ensure_media(&relpath)?;
        Ok(())
    }

    /// signal-cli has deleted these attachments: the next sync drops the vault's copies too, including those not in
    /// the runtime dir. Exactly the names signal-cli deletes (the id and its `.preview`, patch 0029), never a
    /// sanitized form, which could be another attachment's file.
    pub fn forget_attachments<'a>(&self, ids: impl IntoIterator<Item = &'a str>) {
        let Some(session) = self.current_session() else {
            return;
        };
        for id in ids
            .into_iter()
            .filter(|id| !id.is_empty() && !id.contains('/'))
        {
            session.forget_media(&format!("attachments/{id}"));
            session.forget_media(&format!("attachments/{id}.preview"));
        }
    }

    /// One sync-then-evict pass. `true`: clean (including "nothing to do").
    /// `false`: the sync itself failed and should be retried on the next
    /// trigger — logged with no secret material, same as every other
    /// `Error` in this codebase.
    fn sync_once(&self) -> bool {
        if self.inner.disabled || self.inner.erased.load(Ordering::SeqCst) {
            return true;
        }
        let Some(session) = self.current_session() else {
            return true;
        };
        #[cfg(test)]
        self.inner.sync_attempts.fetch_add(1, Ordering::SeqCst);
        if let Err(e) = session.sync() {
            log::warn!("vault: sync failed, will retry on the next trigger: {e}");
            return false;
        }
        if let Err(e) = session.evict_media(DEFAULT_MEDIA_BUDGET_BYTES, DEFAULT_MEDIA_IDLE) {
            // Eviction failing doesn't mean the sync did; never worth
            // retrying the sync itself over this.
            log::warn!("vault: eviction after a sync didn't complete: {e}");
        }
        true
    }

    /// The vault half of shutdown; the signal-cli-process half
    /// (`service::Service::stop_backend`) must already have completed by
    /// the time this is called, so the final sync never races a still-live
    /// signal-cli writing to the same files. Bounded to about
    /// [`SHUTDOWN_BUDGET`]: past that, the runtime dir is left exactly as it
    /// is, for the next launch's crash recovery (docs/agents/ENCRYPTION.md).
    pub async fn shutdown(self: &Arc<Self>) {
        // Closing the session waits for a sync that is mid-pass, so that wait
        // is inside the budget too.
        let bridge = self.clone();
        let result = tokio::time::timeout(
            SHUTDOWN_BUDGET,
            tokio::task::spawn_blocking(move || {
                let session = bridge
                    .inner
                    .session
                    .lock()
                    .expect("vault session lock")
                    .take();
                session.map_or(Ok(()), |s| s.finish())
            }),
        )
        .await;
        match result {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => log::warn!(
                "vault: the final sync on shutdown failed ({e}); the runtime dir is left for crash recovery."
            ),
            Ok(Err(_)) => log::warn!("vault: the shutdown task panicked."),
            Err(_) => log::warn!(
                "vault: the final sync didn't finish within {SHUTDOWN_BUDGET:?}; leaving the runtime dir for crash recovery."
            ),
        }
    }

    /// `storage::StorageService`'s erase hook (docs/agents/ENCRYPTION.md, "Erase"):
    /// discards the session *without* syncing it first — erasing can't be
    /// allowed to re-create what it just deleted — and wipes the runtime dir
    /// directly. Marks the bridge erased for good: `storage_erase_all`
    /// already consumed the one instance lock this process will ever get
    /// (see [`spawn_config_dir`](Self::spawn_config_dir)), so no vault can be
    /// rebuilt here even after a fresh `storage_setup` in the same run.
    pub fn discard(&self) {
        self.inner.erased.store(true, Ordering::SeqCst);
        self.inner
            .pending_parts
            .lock()
            .expect("vault pending parts lock")
            .take();
        let Some(session) = self
            .inner
            .session
            .lock()
            .expect("vault session lock")
            .take()
        else {
            return;
        };
        let runtime_dir = session.runtime_dir().to_path_buf();
        // Waits for a sync or hydration already in flight and refuses any that
        // starts later, so nothing touches the vault or recreates the runtime
        // dir once it is wiped below. No final sync: dropped, not finished.
        session.quiesce();
        drop(session);
        if let Err(e) = std::fs::remove_dir_all(&runtime_dir)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("vault: couldn't wipe the runtime dir while erasing: {e}");
        }
    }

    #[cfg(test)]
    fn sync_attempts(&self) -> usize {
        self.inner.sync_attempts.load(Ordering::SeqCst)
    }
}

/// Debounces triggers into a sync about [`DEBOUNCE`] after the last one
/// (a burst of triggers settles into one sync), with a [`PERIODIC`] fallback
/// while dirty. Exits once every sender (every [`VaultBridge::trigger`]
/// caller) is gone — in practice, never, for the life of the app.
pub async fn run_sync_loop(bridge: Arc<VaultBridge>, mut trigger_rx: mpsc::UnboundedReceiver<()>) {
    let mut ticker = interval(PERIODIC);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ticker.tick().await; // the first tick fires immediately; skip it.
    let mut dirty = false;
    loop {
        tokio::select! {
            signal = trigger_rx.recv() => {
                let Some(()) = signal else { break };
                dirty = true;
                // Let any further trigger within the next `DEBOUNCE` reset
                // the window, so a burst settles into exactly one sync.
                loop {
                    tokio::select! {
                        () = sleep(DEBOUNCE) => break,
                        again = trigger_rx.recv() => match again {
                            Some(()) => dirty = true,
                            None => return,
                        },
                    }
                }
            }
            _ = ticker.tick() => {}
        }
        if dirty || bridge.inner.continuous.load(Ordering::SeqCst) {
            let bridge = bridge.clone();
            let clean = tokio::task::spawn_blocking(move || bridge.sync_once())
                .await
                .unwrap_or(false);
            dirty = !clean;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aead::Key32;
    use crate::vault::{InstanceLock, VAULT_ID_LEN, Vault};
    use std::fs;
    use tempfile::TempDir;

    /// Removed on drop (rather than left under `/tmp/snowdrop-*` forever).
    fn temp_dir(name: &str) -> TempDir {
        tempfile::Builder::new()
            .prefix(&format!(
                "snowdrop-vault-bridge-test-{}-{name}-",
                std::process::id()
            ))
            .tempdir()
            .unwrap()
    }

    fn write_file(dir: &Path, relpath: &str, contents: &[u8]) {
        let path = dir.join(relpath);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
    }

    /// A vault pre-populated with a non-media file and an attachment, plus
    /// the `(Vault, PathBuf, InstanceLock)` triple a real
    /// `StorageService::vault_session_parts()` would hand over — built
    /// straight from `Vault`/`InstanceLock`, so these tests never need a
    /// real `StorageService` or keyring. The `TempDir` guard is returned
    /// alongside the parts: it must outlive every use of the paths inside
    /// them (in particular the runtime dir a `VaultSession` restores into),
    /// so callers keep it bound for the rest of the test rather than letting
    /// it drop here.
    fn fixture(name: &str) -> (TempDir, VaultSessionParts) {
        let base = temp_dir(name);
        let seed = base.path().join("seed");
        write_file(&seed, "data/account", b"account data");
        write_file(&seed, "attachments/photo.jpg", b"fake jpeg bytes");
        let vault = Vault::open(
            &base.path().join("vault"),
            Key32::random(),
            [1u8; VAULT_ID_LEN],
        )
        .unwrap();
        vault.sync(&seed).unwrap();
        let runtime_dir = base.path().join("runtime");
        let lock = InstanceLock::acquire(&base.path().join("app-data")).unwrap();
        (base, (vault, runtime_dir, lock))
    }

    fn always_unlocked() -> IsUnlocked {
        Box::new(|| true)
    }

    fn always_locked() -> IsUnlocked {
        Box::new(|| false)
    }

    /// Hands `parts` out exactly once, like the real
    /// `StorageService::vault_session_parts` — and passes the fixture's
    /// `TempDir` guard through unchanged, for the caller to keep alive.
    fn once(fixture: (TempDir, VaultSessionParts)) -> (TempDir, TakeSessionParts) {
        let (guard, parts) = fixture;
        let slot = Mutex::new(Some(parts));
        (
            guard,
            Box::new(move || {
                slot.lock()
                    .expect("fixture lock")
                    .take()
                    .ok_or_else(|| Error::new(ErrorKind::StorageLocked, "already handed over"))
            }),
        )
    }

    /// Every allow-listed call that writes signal-cli state (the account
    /// database, the profile or sticker stores, trust, configuration) and so
    /// has to reach the vault soon, not on whatever sync happens to follow.
    const SYNC_TRIGGERS: &[&str] = &[
        "send",
        "sendReaction",
        "sendAdminDelete",
        "sendPinMessage",
        "sendUnpinMessage",
        "sendPollCreate",
        "sendPollVote",
        "sendPollTerminate",
        "sendMessageRequestResponse",
        "sendReceipt",
        "sendSyncRequest",
        "sendDeleteForMeSync",
        "updateGroup",
        "updateContact",
        "finishLink",
        "remoteDelete",
        "block",
        "unblock",
        "quitGroup",
        "updateProfile",
        "trust",
        "updateConfiguration",
        "registerHistoryStickerPack",
        "installKnownStickerPack",
        "requestAttachmentBackfill",
        // Removes attachment files and stored pointers from signal-cli's data.
        "deleteAttachments",
        // A profile avatar fetch refreshes a stale profile in the database.
        "getAvatar",
    ];

    /// Allow-listed calls that only read (or only detect something), or that
    /// are skipped on purpose.
    const NOT_TRIGGERS: &[&str] = &[
        "sendTyping",
        "listContacts",
        "listGroups",
        "getUserStatus",
        "getAttachment",
        "getSticker",
        "listStickerPacks",
        "getHistoryDirectory",
        "getHistoryChat",
        "readHistory",
        "getHistoryReadState",
        "startLink",
        "listAccounts",
        "getConfiguration",
        "version",
        "listIdentities",
    ];

    #[test]
    fn calls_that_change_signal_cli_state_trigger_a_sync() {
        for method in SYNC_TRIGGERS {
            assert!(triggers_sync(method), "{method}");
        }
        for method in NOT_TRIGGERS {
            assert!(!triggers_sync(method), "{method}");
        }
    }

    #[test]
    fn every_allowed_method_is_classified_as_trigger_or_not() {
        for method in crate::rpc_guard::ALLOWED_METHODS {
            assert!(
                SYNC_TRIGGERS.contains(method) || NOT_TRIGGERS.contains(method),
                "{method} is allow-listed but neither listed as a sync trigger nor as read-only; decide which"
            );
        }
        for method in SYNC_TRIGGERS.iter().chain(NOT_TRIGGERS) {
            assert!(
                crate::rpc_guard::ALLOWED_METHODS.contains(method),
                "{method} is no longer allow-listed"
            );
        }
    }

    #[test]
    fn attachment_id_is_sanitized_like_signal_clis_own_store() {
        assert_eq!(attachment_relpath("abc123.jpg"), "attachments/abc123.jpg");
        assert_eq!(attachment_relpath("weird id!@#"), "attachments/weird_id___");
    }

    #[test]
    fn disabled_bridge_keeps_the_fallback_dir_and_is_a_no_op_everywhere() {
        let bridge = VaultBridge::disabled();
        let fallback = PathBuf::from("/data/signal-cli");
        assert_eq!(bridge.spawn_config_dir(&fallback).unwrap(), fallback);
        bridge.ensure_attachment("anything").unwrap();
        bridge.trigger(); // must not panic or hang with no loop driving it
        // sync_once's early return for "disabled" is itself a success case
        // (nothing to retry), not a failure one:
        assert!(bridge.sync_once());
    }

    #[test]
    fn locked_storage_fails_fast_without_touching_session_parts() {
        let (bridge, _rx) = VaultBridge::new(
            false,
            always_locked(),
            Box::new(|| panic!("must not be called while locked")),
        );
        let err = bridge.spawn_config_dir(Path::new("/fallback")).unwrap_err();
        assert_eq!(err.kind, ErrorKind::StorageLocked);
    }

    #[test]
    fn spawn_dir_restores_non_media_excludes_media_and_is_reused() {
        let (_guard, take_parts) = once(fixture("restore"));
        let (bridge, _rx) = VaultBridge::new(false, always_unlocked(), take_parts);
        let fallback = PathBuf::from("/should-not-be-used");
        let dir = bridge.spawn_config_dir(&fallback).unwrap();
        assert!(dir.join("data/account").exists());
        assert!(
            !dir.join("attachments/photo.jpg").exists(),
            "media must not be restored up front"
        );

        bridge.ensure_attachment("photo.jpg").unwrap();
        assert_eq!(
            fs::read(dir.join("attachments/photo.jpg")).unwrap(),
            b"fake jpeg bytes"
        );

        // A reconnect reuses the same session/dir rather than erroring (the
        // one-shot `take_session_parts` was already spent above).
        assert_eq!(bridge.spawn_config_dir(&fallback).unwrap(), dir);
    }

    #[test]
    fn a_failed_session_start_keeps_the_lock_and_a_retry_succeeds() {
        let (guard, parts) = fixture("start-retry");
        let runtime_dir = parts.1.clone();
        let app_data = guard.path().join("app-data");
        // A file where the runtime dir should be: the restore can't use it.
        fs::write(&runtime_dir, b"in the way").unwrap();
        let (_guard, take_parts) = once((guard, parts));
        let (bridge, _rx) = VaultBridge::new(false, always_unlocked(), take_parts);

        let err = bridge.spawn_config_dir(Path::new("/fallback")).unwrap_err();
        // The real failure, not a made-up "locked": storage is unlocked.
        assert_ne!(err.kind, ErrorKind::StorageLocked);
        // The instance lock is still held (a second instance can't start).
        assert!(
            InstanceLock::acquire(&app_data).is_err(),
            "the failed start released the instance lock"
        );

        fs::remove_file(&runtime_dir).unwrap();
        // `once` hands its parts out a single time, so this only works if the
        // bridge kept what the failed start was given.
        let dir = bridge.spawn_config_dir(Path::new("/fallback")).unwrap();
        assert!(dir.join("data/account").exists());
    }

    #[test]
    fn a_real_error_from_taking_the_parts_reaches_the_caller() {
        let (bridge, _rx) = VaultBridge::new(
            false,
            always_unlocked(),
            Box::new(|| Err(Error::new(ErrorKind::NoRamDir, "no RAM dir in this test"))),
        );
        let err = bridge.spawn_config_dir(Path::new("/fallback")).unwrap_err();
        assert_eq!(err.kind, ErrorKind::NoRamDir);
    }

    #[test]
    fn ensure_attachment_rejects_a_traversal_id() {
        let (_guard, take_parts) = once(fixture("traversal"));
        let (bridge, _rx) = VaultBridge::new(false, always_unlocked(), take_parts);
        bridge.spawn_config_dir(Path::new("/fallback")).unwrap();
        // ".." has no characters `attachment_relpath` replaces, so it must be
        // `ensure_media`'s own `validate_relpath` that catches it.
        let err = bridge.ensure_attachment("..").unwrap_err();
        assert_eq!(err.kind, ErrorKind::VaultCorrupt);
    }

    #[tokio::test(start_paused = true)]
    async fn debounce_coalesces_a_burst_of_triggers_into_one_sync() {
        let (_guard, take_parts) = once(fixture("debounce"));
        let (bridge, rx) = VaultBridge::new(false, always_unlocked(), take_parts);
        bridge.spawn_config_dir(Path::new("/fallback")).unwrap();
        let handle = tokio::spawn(run_sync_loop(bridge.clone(), rx));

        for _ in 0..5 {
            bridge.trigger();
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        // The debounce window (2s) plus slack for the sync itself.
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        assert_eq!(
            bridge.sync_attempts(),
            1,
            "a burst of triggers must settle into exactly one sync"
        );

        bridge.trigger();
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        assert_eq!(
            bridge.sync_attempts(),
            2,
            "a later, separate trigger gets its own sync"
        );

        handle.abort();
    }

    /// snowdrop-daemon writes with no request from the UI (prekeys, refreshed profiles, group and storage state),
    /// so while it runs the periodic pass needs no trigger.
    #[tokio::test(start_paused = true)]
    async fn a_continuous_bridge_syncs_every_period_without_a_trigger() {
        let (_guard, take_parts) = once(fixture("continuous"));
        let (bridge, rx) = VaultBridge::new(false, always_unlocked(), take_parts);
        bridge.spawn_config_dir(Path::new("/fallback")).unwrap();
        let handle = tokio::spawn(run_sync_loop(bridge.clone(), rx));

        sleep(PERIODIC * 2 + Duration::from_secs(1)).await;
        assert_eq!(bridge.sync_attempts(), 0, "nothing marked it dirty");
        bridge.set_continuous(true);
        sleep(PERIODIC * 2).await;
        assert_eq!(bridge.sync_attempts(), 2);
        bridge.set_continuous(false);
        sleep(PERIODIC * 2).await;
        assert_eq!(bridge.sync_attempts(), 2);
        handle.abort();
    }

    #[test]
    fn commit_now_commits_everything_at_once_or_nothing() {
        let (guard, parts, key) = keyed_fixture("commit-now");
        let vault_dir = guard.path().join("vault");
        let (_guard, take_parts) = once((guard, parts));
        let (bridge, _rx) = VaultBridge::new(false, always_unlocked(), take_parts);
        let dir = bridge.spawn_config_dir(Path::new("/fallback")).unwrap();
        let committed = || {
            let vault = Vault::open(
                &vault_dir,
                Key32::from_slice(&key).unwrap(),
                [1u8; VAULT_ID_LEN],
            )
            .unwrap();
            let restored = temp_dir("commit-now-restored");
            vault.restore(restored.path(), |_| true).unwrap();
            fs::read(restored.path().join("data/account")).unwrap()
        };

        fs::write(dir.join("data/account"), b"changed").unwrap();
        // A store that cannot be backed up: the rest of the change must not go in without it.
        write_file(&dir, "data/daemon/store.db", b"not a database");
        assert!(bridge.commit_now().is_err());
        assert_eq!(committed(), b"account data");

        fs::remove_file(dir.join("data/daemon/store.db")).unwrap();
        bridge.commit_now().unwrap();
        assert_eq!(committed(), b"changed");
    }

    #[tokio::test]
    async fn shutdown_does_a_final_sync_then_wipes_the_runtime_dir() {
        let (_guard, take_parts) = once(fixture("shutdown"));
        let (bridge, _rx) = VaultBridge::new(false, always_unlocked(), take_parts);
        let dir = bridge.spawn_config_dir(Path::new("/fallback")).unwrap();
        fs::write(dir.join("data/account"), b"changed just before shutdown").unwrap();

        bridge.shutdown().await;
        assert!(
            !dir.exists(),
            "the runtime dir must be wiped after a clean shutdown"
        );
    }

    /// Whether `ticks` goes on counting while the thread this is called on waits.
    fn goes_on(ticks: &std::sync::atomic::AtomicUsize) -> bool {
        let enough = ticks.load(Ordering::SeqCst) + 10;
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while ticks.load(Ordering::SeqCst) < enough {
            if std::time::Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    /// Shutdown waits for a sync that is mid-pass (it holds the session
    /// mutex), and that wait belongs on the blocking pool, inside the
    /// budget: on a single-threaded runtime a heartbeat keeps ticking.
    #[tokio::test(flavor = "current_thread")]
    async fn shutdown_waits_for_a_running_sync_without_blocking_the_runtime() {
        use std::sync::atomic::AtomicUsize;
        let (_guard, take_parts) = once(fixture("shutdown-behind-sync"));
        let (bridge, _rx) = VaultBridge::new(false, always_unlocked(), take_parts);
        bridge.spawn_config_dir(Path::new("/fallback")).unwrap();

        let ticks = Arc::new(AtomicUsize::new(0));
        let beat = {
            let ticks = ticks.clone();
            tokio::spawn(async move {
                loop {
                    sleep(Duration::from_millis(10)).await;
                    ticks.fetch_add(1, Ordering::SeqCst);
                }
            })
        };
        let (held, is_held) = tokio::sync::oneshot::channel();
        let holder = {
            let (bridge, ticks) = (bridge.clone(), ticks.clone());
            std::thread::spawn(move || {
                let _held = bridge.inner.session.lock().unwrap();
                held.send(()).unwrap();
                // Until the runtime went on meanwhile, however long that takes.
                goes_on(&ticks)
            })
        };
        is_held.await.unwrap();
        bridge.shutdown().await;
        beat.abort();
        assert!(
            holder.join().unwrap(),
            "the runtime was blocked while shutdown waited for the session"
        );
    }

    #[tokio::test]
    async fn discard_wipes_without_syncing_and_cant_rebuild() {
        let (_guard, take_parts) = once(fixture("erase"));
        let (bridge, _rx) = VaultBridge::new(false, always_unlocked(), take_parts);
        let dir = bridge.spawn_config_dir(Path::new("/fallback")).unwrap();
        fs::write(
            dir.join("data/account"),
            b"unsynced change, must be discarded",
        )
        .unwrap();

        bridge.discard();
        assert!(!dir.exists(), "the runtime dir must be wiped");
        assert_eq!(bridge.sync_attempts(), 0, "discard must never sync");

        // Once erased, the bridge refuses to rebuild a session even though
        // storage reports unlocked — there's no instance lock left to give it.
        let err = bridge.spawn_config_dir(Path::new("/fallback")).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Internal);
        // sync_once treats "erased" the same as "nothing to do": a clean
        // `true`, never a failure to retry.
        assert!(bridge.sync_once());
    }

    // A sync no longer holds anything media hydration needs.

    fn keyed_fixture(name: &str) -> (TempDir, VaultSessionParts, Vec<u8>) {
        let base = temp_dir(name);
        let seed = base.path().join("seed");
        write_file(&seed, "data/account", b"account data");
        write_file(&seed, "attachments/photo.jpg", b"fake jpeg bytes");
        let key = Key32::random();
        let key_bytes = key.as_bytes().to_vec();
        let vault = Vault::open(&base.path().join("vault"), key, [1u8; VAULT_ID_LEN]).unwrap();
        vault.sync(&seed).unwrap();
        let runtime_dir = base.path().join("runtime");
        let lock = InstanceLock::acquire(&base.path().join("app-data")).unwrap();
        (base, (vault, runtime_dir, lock), key_bytes)
    }

    #[test]
    fn hydration_completes_while_a_sync_is_running() {
        use crate::vault::test_hooks;
        let (guard, parts) = fixture("hydrate-during-sync");
        let vault_dir = guard.path().join("vault");
        let (_guard, take_parts) = once((guard, parts));
        let (bridge, _rx) = VaultBridge::new(false, always_unlocked(), take_parts);
        let dir = bridge.spawn_config_dir(Path::new("/fallback")).unwrap();

        // Give the sync something to copy, then park it mid-copy.
        fs::write(
            dir.join("data/account"),
            b"changed, so the sync has work to do",
        )
        .unwrap();
        let mut park = test_hooks::park_at(&vault_dir, "copy");
        let syncing = {
            let bridge = bridge.clone();
            std::thread::spawn(move || bridge.sync_once())
        };
        assert!(
            park.wait_entered(Duration::from_secs(10)),
            "the sync never started copying"
        );

        let (tx, rx) = std::sync::mpsc::channel();
        {
            let bridge = bridge.clone();
            std::thread::spawn(move || tx.send(bridge.ensure_attachment("photo.jpg")).unwrap());
        }
        let hydrated = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("hydration waited for the sync");
        hydrated.unwrap();
        assert_eq!(
            fs::read(dir.join("attachments/photo.jpg")).unwrap(),
            b"fake jpeg bytes"
        );

        park.release();
        assert!(syncing.join().unwrap());
    }

    /// Shutdown while a sync is mid-pass waits for it (inside the budget),
    /// then its own final sync captures the latest state and wipes the dir.
    #[tokio::test(flavor = "multi_thread")]
    async fn shutdown_during_a_sync_waits_for_it_and_loses_nothing() {
        use crate::vault::test_hooks;
        let (guard, parts, key) = keyed_fixture("shutdown-during-sync");
        let vault_dir = guard.path().join("vault");
        let (_guard, take_parts) = once((guard, parts));
        let (bridge, _rx) = VaultBridge::new(false, always_unlocked(), take_parts);
        let dir = bridge.spawn_config_dir(Path::new("/fallback")).unwrap();
        fs::write(dir.join("data/account"), b"first change").unwrap();
        let mut park = test_hooks::park_at(&vault_dir, "copy");
        let syncing = {
            let bridge = bridge.clone();
            tokio::task::spawn_blocking(move || bridge.sync_once())
        };
        assert!(tokio::task::block_in_place(
            || park.wait_entered(Duration::from_secs(10))
        ));
        fs::write(
            dir.join("data/account"),
            b"second change, after the sync walked",
        )
        .unwrap();

        let closed = test_hooks::notify_at(&vault_dir, "closed");
        let shutting_down = {
            let bridge = bridge.clone();
            tokio::spawn(async move { bridge.shutdown().await })
        };
        assert!(tokio::task::block_in_place(
            || closed.wait(Duration::from_secs(10))
        ));
        sleep(Duration::from_millis(50)).await;
        assert!(
            !shutting_down.is_finished(),
            "shutdown ran over a sync that was mid-pass"
        );
        park.release();
        syncing.await.unwrap();
        shutting_down.await.unwrap();

        assert!(!dir.exists(), "the runtime dir must be wiped");
        let check = Vault::open(
            &vault_dir,
            Key32::from_slice(&key).unwrap(),
            [1u8; VAULT_ID_LEN],
        )
        .unwrap();
        let restored = temp_dir("shutdown-during-sync-restored");
        check.restore(restored.path(), |_| true).unwrap();
        assert_eq!(
            fs::read(restored.path().join("data/account")).unwrap(),
            b"second change, after the sync walked"
        );
        assert_eq!(
            fs::read(restored.path().join("attachments/photo.jpg")).unwrap(),
            b"fake jpeg bytes"
        );
    }

    /// Erase while a sync is mid-pass waits for it, never syncs afterwards,
    /// and leaves the runtime dir wiped even with a hydration right behind it.
    #[test]
    fn discard_during_a_sync_waits_for_it_and_nothing_runs_after() {
        use crate::vault::test_hooks;
        let (guard, parts) = fixture("discard-during-sync");
        let vault_dir = guard.path().join("vault");
        let (_guard, take_parts) = once((guard, parts));
        let (bridge, _rx) = VaultBridge::new(false, always_unlocked(), take_parts);
        let dir = bridge.spawn_config_dir(Path::new("/fallback")).unwrap();
        fs::write(dir.join("data/account"), b"changed").unwrap();
        let mut park = test_hooks::park_at(&vault_dir, "copy");
        let syncing = {
            let bridge = bridge.clone();
            std::thread::spawn(move || bridge.sync_once())
        };
        assert!(park.wait_entered(Duration::from_secs(10)));

        let closed = test_hooks::notify_at(&vault_dir, "closed");
        let done = Arc::new(AtomicBool::new(false));
        let discarding = {
            let (bridge, done) = (bridge.clone(), done.clone());
            std::thread::spawn(move || {
                bridge.discard();
                done.store(true, Ordering::SeqCst);
            })
        };
        assert!(closed.wait(Duration::from_secs(10)));
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            !done.load(Ordering::SeqCst),
            "discard ran over a sync that was mid-pass"
        );
        park.release();
        syncing.join().unwrap();
        discarding.join().unwrap();

        assert!(!dir.exists(), "the runtime dir must be wiped");
        // A hydration or sync arriving now finds no session and does nothing.
        bridge.ensure_attachment("photo.jpg").unwrap();
        assert!(!dir.exists(), "a late hydration recreated the runtime dir");
        assert!(bridge.sync_once());
        assert_eq!(
            bridge.sync_attempts(),
            1,
            "only the sync that was already running may have run"
        );
    }
}
