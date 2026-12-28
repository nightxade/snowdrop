//! The shell's encrypted storage for the app. Everything it does can take a while: the keys are
//! made slow to guess on purpose, and the keyring may ask the user.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use snowdrop_core::error::{Error, Result};
use snowdrop_core::storage::{
    KeyringKind, LockedBy, Methods, Secret, Storage, StorageState, StorageStatus, Unlock, Unusable,
};
use snowdrop_shell::control;
use snowdrop_shell::error::Error as ShellError;
use snowdrop_shell::export_crypto::seal_export;
use snowdrop_shell::secrets::SecretStore;
use snowdrop_shell::service::Service;
use snowdrop_shell::storage::{
    SetupMode, StorageService, StorageStatus as ShellStatus, UnlockMethod,
};

use crate::{Worker, to_core};

/// Closes the app and starts it again; answers only if it can't.
type Restart = Box<dyn Fn() -> LocalBoxFuture<'static, Result<()>>>;

pub struct EncryptedStorage<S: SecretStore> {
    worker: Worker,
    storage: Arc<Mutex<StorageService<S>>>,
    service: Arc<Service>,
    restart: Restart,
}

impl<S: SecretStore> fmt::Debug for EncryptedStorage<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncryptedStorage").finish_non_exhaustive()
    }
}

impl<S: SecretStore + 'static> EncryptedStorage<S> {
    pub fn new(
        worker: Worker,
        storage: Arc<Mutex<StorageService<S>>>,
        service: Arc<Service>,
        restart: impl Fn() -> LocalBoxFuture<'static, Result<()>> + 'static,
    ) -> Self {
        Self {
            worker,
            storage,
            service,
            restart: Box::new(restart),
        }
    }

    /// Does this to the storage, and tells how it is then.
    async fn change(
        &self,
        change: impl FnOnce(&mut StorageService<S>) -> Result<ShellStatus, ShellError> + Send + 'static,
    ) -> Result<StorageStatus> {
        let (storage, service) = (Arc::clone(&self.storage), Arc::clone(&self.service));
        let changed = self.worker.block(move || {
            let mut storage = storage.lock().unwrap_or_else(PoisonError::into_inner);
            let status = change(&mut storage)?;
            drop(storage);
            Ok(control::live_status(status, &service))
        });
        changed.await.map(|s| status(&s)).map_err(|e| to_core(&e))
    }
}

fn status(shell: &ShellStatus) -> StorageStatus {
    let state = match (shell.state, shell.reason) {
        _ if shell.restart_required => StorageState::Over,
        ("unlocked", _) => StorageState::Unlocked,
        ("unavailable", Some("alreadyRunning")) => {
            StorageState::Unavailable(Unusable::AlreadyRunning)
        }
        ("unavailable", _) => StorageState::Unavailable(Unusable::NoRamDir),
        ("locked", reason) => StorageState::Locked(match reason {
            Some("keyringUnavailable") => LockedBy::KeyringUnavailable,
            Some("keyringLocked") => LockedBy::KeyringLocked,
            Some("keyringSecretMissing") => LockedBy::KeyringSecretMissing,
            _ => LockedBy::PassphraseRequired,
        }),
        _ => StorageState::NeedsSetup,
    };
    StorageStatus {
        state,
        methods: Methods {
            keyring: shell.has_keyring,
            recovery: shell.has_recovery,
            passphrase: shell.has_passphrase,
        },
        keyring_kind: match shell.keyring_backend {
            "macos-keychain" => KeyringKind::MacKeychain,
            "windows" => KeyringKind::WindowsCredentials,
            _ => KeyringKind::SecretService,
        },
        is_outside: shell.vault_disabled,
        has_plain_copy: shell.legacy_plaintext,
    }
}

#[async_trait(?Send)]
impl<S: SecretStore + 'static> Storage for EncryptedStorage<S> {
    async fn status(&self) -> Result<StorageStatus> {
        let (storage, service) = (Arc::clone(&self.storage), Arc::clone(&self.service));
        let threads = self.worker.threads().clone();
        let asked = self
            .worker
            .block(move || control::status(&storage, &service, &threads));
        Ok(status(&asked.await))
    }

    async fn has_keyring(&self) -> Result<bool> {
        let storage = Arc::clone(&self.storage);
        let asked = self.worker.block(move || {
            // It may have to ask the user: the storage is not kept from anyone meanwhile.
            let keyring = storage
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .keyring_slot();
            keyring.status().available
        });
        Ok(asked.await)
    }

    async fn set_up(&self, passphrase: Option<Secret>) -> Result<StorageStatus> {
        let set_up = move |storage: &mut StorageService<S>| match &passphrase {
            None => storage.setup_new(SetupMode::Keyring, None),
            Some(passphrase) => storage.setup_new(SetupMode::Passphrase, Some(passphrase.reveal())),
        };
        self.change(set_up).await
    }

    async fn unlock(&self, with: Unlock, remember: bool) -> Result<StorageStatus> {
        let (storage, service) = (Arc::clone(&self.storage), Arc::clone(&self.service));
        let threads = self.worker.threads().clone();
        let unlocked = self.worker.block(move || {
            let (method, secret) = match &with {
                Unlock::Recovery(key) => (UnlockMethod::Recovery, key.reveal()),
                Unlock::Passphrase(typed) => (UnlockMethod::Passphrase, typed.reveal()),
            };
            control::unlock(&storage, &service, &threads, method, secret, remember)
        });
        unlocked.await.map(|s| status(&s)).map_err(|e| to_core(&e))
    }

    async fn create_recovery(&self) -> Result<Secret> {
        let storage = Arc::clone(&self.storage);
        let made = self.worker.block(move || {
            let mut storage = storage.lock().unwrap_or_else(PoisonError::into_inner);
            let (key, _) = storage.create_recovery()?;
            Ok(Secret::new(key.to_string()))
        });
        made.await.map_err(|error: ShellError| to_core(&error))
    }

    async fn confirm_recovery(&self) -> Result<StorageStatus> {
        self.change(StorageService::confirm_recovery).await
    }

    async fn remove_recovery(&self) -> Result<StorageStatus> {
        self.change(StorageService::remove_recovery).await
    }

    async fn set_passphrase(&self, passphrase: Option<Secret>) -> Result<StorageStatus> {
        let set = move |storage: &mut StorageService<S>| {
            storage.set_passphrase(passphrase.as_ref().map(Secret::reveal))
        };
        self.change(set).await
    }

    async fn enroll_keyring(&self) -> Result<StorageStatus> {
        self.change(StorageService::enroll_keyring).await
    }

    async fn seal_export(&self, passphrase: Secret, plain: Vec<u8>) -> Result<Vec<u8>> {
        let sealed = self
            .worker
            .block(move || seal_export(passphrase.reveal(), &plain));
        sealed.await.map_err(|error| to_core(&error))
    }

    async fn sign_out(&self) -> Result<Vec<String>> {
        let (storage, service) = (Arc::clone(&self.storage), Arc::clone(&self.service));
        let done = self
            .worker
            .block(move || control::sign_out(&storage, &service));
        match done.await {
            Ok(done) => Ok(done.failures),
            Err(error) => Err::<_, Error>(to_core(&error)),
        }
    }

    async fn erase_all(&self) -> Result<Vec<String>> {
        let (storage, service) = (Arc::clone(&self.storage), Arc::clone(&self.service));
        // The user typed it: the interface asks for the same word.
        let erased = self
            .worker
            .block(move || control::erase_all(&storage, &service, "ERASE"));
        match erased.await {
            Ok(erased) => Ok(erased.failures),
            Err(error) => Err::<_, Error>(to_core(&error)),
        }
    }

    async fn restart(&self) -> Result<()> {
        (self.restart)().await
    }
}
