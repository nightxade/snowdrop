//! The steps that need both storage and the service, in the order that keeps
//! them safe. They block (key derivation, the keyring, files): call them from a
//! worker thread, never from the UI thread or inside an async task.

use std::sync::{Arc, Mutex};

use tokio::runtime::Handle;

use crate::configdir::ConfigService;
use crate::error::Error;
use crate::secrets::SecretStore;
use crate::service::Service;
use crate::storage::{self, StorageService, StorageStatus, UnlockMethod};
use crate::vault_bridge::VaultBridge;

/// What erasing or signing out left behind.
#[derive(Debug)]
pub struct EraseResult {
    pub status: StorageStatus,
    /// Best-effort: every item is attempted regardless, and anything that
    /// failed is named here (with the home folder written as `~`).
    pub failures: Vec<String>,
}

/// The status as the UI must see it: the vault is also off while an external
/// daemon is connected, which only the service knows. Apply it to every status
/// shown.
pub fn live_status(mut status: StorageStatus, service: &Service) -> StorageStatus {
    status.vault_disabled = status.vault_disabled || service.is_external_active();
    status
}

/// Storage just became (or is) open: start signal-cli now if it was linked last
/// time (a no-op otherwise, and after the first attempt). Doesn't wait for it,
/// and never with storage's lock held.
fn prespawn_if_unlocked(status: &StorageStatus, service: &Arc<Service>, runtime: &Handle) {
    if status.state != "unlocked" {
        return;
    }
    let service = service.clone();
    runtime.spawn(async move {
        service.prespawn().await;
    });
}

/// The status, after trying the silent keyring unlock.
pub fn status<S: SecretStore>(
    storage: &Mutex<StorageService<S>>,
    service: &Arc<Service>,
    runtime: &Handle,
) -> StorageStatus {
    // The keyring read happens with no lock on storage held.
    storage::silent_unlock(storage);
    let status = storage.lock().expect("storage lock").current_status();
    prespawn_if_unlocked(&status, service, runtime);
    live_status(status, service)
}

pub fn unlock<S: SecretStore>(
    storage: &Mutex<StorageService<S>>,
    service: &Arc<Service>,
    runtime: &Handle,
    method: UnlockMethod,
    secret: &str,
    remember: bool,
) -> Result<StorageStatus, Error> {
    let status = storage
        .lock()
        .expect("storage lock")
        .unlock(method, secret, remember)?;
    prespawn_if_unlocked(&status, service, runtime);
    Ok(live_status(status, service))
}

/// Registers what has to stop before erase or sign-out delete anything: the
/// config watcher (its folder is deleted next), then the record that would start
/// signal-cli early, signal-cli itself, and the vault session *without* a final
/// sync, which would re-create what is about to be deleted.
pub fn register_erase_hook<S: SecretStore>(
    storage: &mut StorageService<S>,
    service: Arc<Service>,
    vault: Arc<VaultBridge>,
    config: Option<Arc<ConfigService>>,
    runtime: Handle,
) {
    storage.add_on_erase(move || {
        if let Some(config) = &config {
            config.stop();
        }
        service.forget_last_connect();
        runtime.block_on(service.stop_backend());
        vault.discard();
    });
}

/// "Erase all local data". Three locking phases, because the hooks reach into
/// the service, which holds its own lock while calling back into storage:
/// holding storage's lock across them would deadlock against a connect.
/// The process must restart afterwards.
pub fn erase_all<S: SecretStore>(
    storage: &Mutex<StorageService<S>>,
    service: &Service,
    confirm: &str,
) -> Result<EraseResult, Error> {
    let prep = storage.lock().expect("storage lock").begin_erase(confirm)?;
    for hook in &prep.hooks {
        hook();
    }
    let (status, failures) = storage.lock().expect("storage lock").finish_erase(prep)?;
    Ok(erased(status, &failures, service))
}

/// "Sign out": removes this computer's signal-cli vault but keeps `keys.json`
/// and the keyring entry. Locked in phases like [`erase_all`]; the process must
/// restart afterwards.
pub fn sign_out<S: SecretStore>(
    storage: &Mutex<StorageService<S>>,
    service: &Service,
) -> Result<EraseResult, Error> {
    let hooks = storage.lock().expect("storage lock").begin_sign_out()?;
    for hook in &hooks {
        hook();
    }
    let (status, failures) = storage.lock().expect("storage lock").finish_sign_out()?;
    Ok(erased(status, &failures, service))
}

fn erased(status: StorageStatus, failures: &[String], service: &Service) -> EraseResult {
    EraseResult {
        status: live_status(status, service),
        failures: failures
            .iter()
            .map(|f| crate::redact::redact_home_dir(f))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use crate::events::HeldEvent;
    use crate::secrets::FakeStore;
    use crate::service::{EventSink, Paths, StreamState};
    use crate::storage::{SetupMode, StoragePaths};

    struct Quiet;

    impl EventSink for Quiet {
        fn event(&self, _: &HeldEvent) {}
        fn state(&self, _: &StreamState) {}
    }

    struct World {
        dir: tempfile::TempDir,
        storage: Arc<Mutex<StorageService<Arc<FakeStore>>>>,
        service: Arc<Service>,
        runtime: tokio::runtime::Runtime,
    }

    impl World {
        /// Storage set up and unlocked, everything under one temporary folder.
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let app_data = dir.path().join("app-data");
            std::fs::create_dir_all(&app_data).unwrap();
            let ram = dir.path().join("runtime");
            let paths = StoragePaths::new(app_data.clone(), None, false);
            let mut storage = StorageService::new(
                paths,
                Arc::new(FakeStore::new()),
                Box::new(move || Ok(ram.clone())),
            );
            storage.setup().unwrap();
            storage.setup_new(SetupMode::Keyring, None).unwrap();
            let paths = Paths {
                app_data_dir: app_data,
                data_dir: dir.path().join("cli"),
                bundled: None,
            };
            let service = Service::new(paths, Arc::new(Quiet), VaultBridge::disabled());
            let runtime = tokio::runtime::Runtime::new().unwrap();
            Self {
                dir,
                storage: Arc::new(Mutex::new(storage)),
                service,
                runtime,
            }
        }

        fn keys(&self) -> std::path::PathBuf {
            self.dir.path().join("app-data/keys.json")
        }

        /// A hook that records whether storage was free while it ran.
        fn watch_lock(&self) -> Arc<Mutex<Vec<bool>>> {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let (record, storage) = (seen.clone(), Arc::downgrade(&self.storage));
            self.storage.lock().unwrap().add_on_erase(move || {
                let storage = storage.upgrade().unwrap();
                record.lock().unwrap().push(storage.try_lock().is_ok());
            });
            seen
        }
    }

    #[test]
    fn erase_runs_the_hooks_with_storage_unlocked_and_removes_the_keys() {
        let world = World::new();
        register_erase_hook(
            &mut world.storage.lock().unwrap(),
            world.service.clone(),
            VaultBridge::disabled(),
            None,
            world.runtime.handle().clone(),
        );
        let free = world.watch_lock();
        let result = erase_all(&world.storage, &world.service, "ERASE").unwrap();
        assert!(result.failures.is_empty(), "{:?}", result.failures);
        assert!(result.status.restart_required);
        assert_eq!(*free.lock().unwrap(), [true]);
        assert!(!world.keys().exists());
    }

    #[test]
    fn an_unconfirmed_erase_runs_nothing() {
        let world = World::new();
        let free = world.watch_lock();
        let error = erase_all(&world.storage, &world.service, "erase").unwrap_err();
        assert_eq!(error.kind, ErrorKind::Config);
        assert!(free.lock().unwrap().is_empty());
        assert!(world.keys().exists());
    }

    #[test]
    fn sign_out_runs_the_hooks_with_storage_unlocked_and_keeps_the_keys() {
        let world = World::new();
        let free = world.watch_lock();
        let result = sign_out(&world.storage, &world.service).unwrap();
        assert!(result.status.restart_required);
        assert_eq!(*free.lock().unwrap(), [true]);
        assert!(world.keys().exists());
    }

    #[test]
    fn an_open_storage_reports_the_vault_on_while_no_external_daemon_is_connected() {
        let world = World::new();
        let status = status(&world.storage, &world.service, world.runtime.handle());
        assert_eq!(status.state, "unlocked");
        assert!(!status.vault_disabled);
    }
}
