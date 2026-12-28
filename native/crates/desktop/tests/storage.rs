//! The real encrypted storage behind the app's interface, in a folder of its own and with a
//! keyring in memory.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use common::{Shell, on_a_window};
use snowdrop_core::error::ErrorKind;
use snowdrop_core::storage::{LockedBy, Methods, Secret, Storage, StorageState, Unlock};
use snowdrop_desktop::{EncryptedStorage, Worker};
use snowdrop_shell::error::Error;
use snowdrop_shell::export_crypto::open_export;
use snowdrop_shell::secrets::SecretStore;
use snowdrop_shell::storage::{SetupMode, StoragePaths, StorageService};

#[derive(Default)]
struct Keyring(Mutex<HashMap<String, String>>);

impl SecretStore for Keyring {
    fn get(&self, account: &str) -> Result<Option<String>, Error> {
        Ok(self.0.lock().unwrap().get(account).cloned())
    }

    fn set(&self, account: &str, value: &str) -> Result<(), Error> {
        let mut all = self.0.lock().unwrap();
        all.insert(account.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), Error> {
        self.0.lock().unwrap().remove(account);
        Ok(())
    }
}

struct World {
    shell: Shell,
    storage: EncryptedStorage<Keyring>,
    restarts: Rc<Cell<u32>>,
}

impl World {
    fn new(worker: Worker) -> Self {
        let shell = Shell::new(worker, "{}");
        let (data, ram) = (
            shell.folder.path().join("app"),
            shell.folder.path().join("ram"),
        );
        std::fs::create_dir_all(&data).unwrap();
        let paths = StoragePaths::new(data, None, false);
        let resolve = Box::new(move || Ok(ram.clone()));
        let mut storage = StorageService::new(paths, Keyring::default(), resolve);
        storage.setup().unwrap();
        storage.setup_new(SetupMode::Keyring, None).unwrap();
        let restarts = Rc::new(Cell::new(0));
        let counted = Rc::clone(&restarts);
        let storage = EncryptedStorage::new(
            shell.worker.clone(),
            Arc::new(Mutex::new(storage)),
            Arc::clone(&shell.service),
            move || {
                counted.set(counted.get() + 1);
                Box::pin(std::future::ready(Ok(())))
            },
        );
        Self {
            shell,
            storage,
            restarts,
        }
    }

    fn keys(&self) -> bool {
        self.shell.folder.path().join("app/keys.json").exists()
    }
}

#[test]
fn ways_to_unlock_come_and_go_but_the_last_one_stays() {
    on_a_window(async |worker| {
        let World { storage, shell, .. } = World::new(worker);
        let status = storage.status().await.unwrap();
        assert_eq!(status.state, StorageState::Unlocked);
        let only = Methods {
            keyring: true,
            ..Methods::default()
        };
        assert_eq!(status.methods, only);

        let nothing = storage.confirm_recovery().await.unwrap_err();
        assert_eq!(nothing.kind, ErrorKind::Config);
        let key = storage.create_recovery().await.unwrap();
        assert_eq!(key.reveal().split('-').count(), 9);
        assert_eq!(storage.status().await.unwrap().methods, only);
        assert!(storage.confirm_recovery().await.unwrap().methods.recovery);

        let passphrase = Some(Secret::new("a long passphrase"));
        let status = storage.set_passphrase(passphrase).await.unwrap();
        assert!(status.methods.passphrase);
        assert!(!storage.remove_recovery().await.unwrap().methods.recovery);
        let status = storage.set_passphrase(None).await.unwrap();
        assert_eq!(status.methods, only);
        assert_eq!(storage.enroll_keyring().await.unwrap().methods, only);
        shell.stop().await;
    });
}

#[test]
fn a_new_storage_is_set_up_and_locked_ones_are_unlocked() {
    on_a_window(async |worker| {
        let shell = Shell::new(worker, "{}");
        let (data, ram) = (
            shell.folder.path().join("app"),
            shell.folder.path().join("ram"),
        );
        std::fs::create_dir_all(&data).unwrap();
        // What another start of the app finds.
        let open = || {
            let ram = ram.clone();
            let paths = StoragePaths::new(data.clone(), None, false);
            let resolve = Box::new(move || Ok(ram.clone()));
            let mut storage = StorageService::new(paths, Keyring::default(), resolve);
            storage.setup().unwrap();
            EncryptedStorage::new(
                shell.worker.clone(),
                Arc::new(Mutex::new(storage)),
                Arc::clone(&shell.service),
                || Box::pin(std::future::ready(Ok(()))),
            )
        };
        let storage = open();
        assert!(storage.has_keyring().await.unwrap());
        let status = storage.status().await.unwrap();
        assert_eq!(status.state, StorageState::NeedsSetup);
        let passphrase = || Some(Secret::new("a long passphrase"));
        let status = storage.set_up(passphrase()).await.unwrap();
        assert_eq!(status.state, StorageState::Unlocked);
        let key = storage.create_recovery().await.unwrap();
        storage.confirm_recovery().await.unwrap();
        let again = storage.set_up(None).await.unwrap_err();
        assert_eq!(again.kind, ErrorKind::Config);
        drop(storage);

        let storage = open();
        let status = storage.status().await.unwrap();
        let asks = StorageState::Locked(LockedBy::PassphraseRequired);
        assert_eq!(status.state, asks);
        let wrong = Unlock::Passphrase(Secret::new("another one"));
        assert!(storage.unlock(wrong, false).await.is_err());
        assert_eq!(storage.status().await.unwrap().state, asks);
        let status = storage.unlock(Unlock::Recovery(key), false).await.unwrap();
        assert_eq!(status.state, StorageState::Unlocked);
        assert!(!status.methods.keyring);
        drop(storage);

        let storage = open();
        let right = Unlock::Passphrase(passphrase().unwrap());
        let status = storage.unlock(right, true).await.unwrap();
        assert!(status.methods.keyring);
        shell.stop().await;
    });
}

#[test]
fn an_export_opens_with_its_passphrase() {
    on_a_window(async |worker| {
        let World { storage, shell, .. } = World::new(worker);
        let passphrase = Secret::new("for the file");
        let sealed = storage.seal_export(passphrase, b"{}".to_vec()).await;
        let sealed = sealed.unwrap();
        assert_eq!(&**open_export("for the file", &sealed).unwrap(), b"{}");
        assert!(open_export("another one", &sealed).is_err());
        shell.stop().await;
    });
}

#[test]
fn signing_out_takes_the_account_and_keeps_the_keys() {
    on_a_window(async |worker| {
        let world = World::new(worker);
        let vault = world.shell.folder.path().join("app/vault");
        std::fs::create_dir_all(vault.join("old")).unwrap();
        assert!(world.storage.sign_out().await.unwrap().is_empty());
        assert!(world.keys());
        assert!(!vault.exists());
        let status = world.storage.status().await.unwrap();
        assert_eq!(status.state, StorageState::Over);
        world.shell.stop().await;
    });
}

#[test]
fn nothing_is_left_after_an_erase_but_a_restart() {
    on_a_window(async |worker| {
        let world = World::new(worker);
        assert!(world.keys());
        assert!(world.storage.erase_all().await.unwrap().is_empty());
        assert!(!world.keys());
        let status = world.storage.status().await.unwrap();
        assert_eq!(status.state, StorageState::Over);
        assert!(world.storage.create_recovery().await.is_err());
        world.storage.restart().await.unwrap();
        assert_eq!(world.restarts.get(), 1);
        world.shell.stop().await;
    });
}
