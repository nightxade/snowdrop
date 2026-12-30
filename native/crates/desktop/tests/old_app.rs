//! Bringing over what the web app has: its own storage, made by its own code, in a home folder
//! made for the test, and a keyring in memory.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::on_a_window;
use snowdrop_core::error::ErrorKind;
use snowdrop_core::old_app::Copied;
use snowdrop_core::storage::{Methods, Secret, Unlock};
use snowdrop_desktop::OldStorage;
use snowdrop_history::{History, Key32};
use snowdrop_shell::app_id::Env;
use snowdrop_shell::old_app::OldApp;
use snowdrop_shell::secrets::FakeStore;
use snowdrop_shell::vault::InstanceLock;
use tempfile::TempDir;

const OWN: [u8; 32] = [9; 32];

fn golden() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../moving/tests/golden")
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if from.is_dir() {
            copy(&from, &to);
        } else {
            fs::copy(from, to).unwrap();
        }
    }
}

struct Home {
    folder: TempDir,
    old: OldApp,
}

impl Home {
    /// Without anything in it.
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let env = Env {
            home: Some(folder.path().into()),
            ..Env::default()
        };
        let old = OldApp::resolve(&env).unwrap();
        Self { folder, old }
    }

    fn with_the_old_app() -> Self {
        let home = Self::new();
        copy(&golden().join("old"), &home.old.data_dir);
        home
    }

    fn storage(&self, worker: snowdrop_desktop::Worker) -> OldStorage<Arc<FakeStore>> {
        OldStorage::new(worker, self.old.clone(), Arc::default())
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// Every file of the old app, with what is in it.
    fn everything(&self) -> Vec<(PathBuf, Vec<u8>)> {
        fn all(folder: &Path, found: &mut Vec<(PathBuf, Vec<u8>)>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    all(&path, found);
                } else {
                    let bytes = fs::read(&path).unwrap();
                    found.push((path, bytes));
                }
            }
        }
        let mut found = Vec::new();
        all(&self.old.data_dir, &mut found);
        found.sort();
        found
    }
}

fn passphrase() -> Unlock {
    let typed = fs::read_to_string(golden().join("keys.txt")).unwrap();
    let first = typed.lines().next().unwrap();
    Unlock::Passphrase(Secret::new(first))
}

fn key() -> Key32 {
    Key32::from_slice(&OWN).unwrap()
}

#[test]
fn it_is_only_there_with_its_key_file_and_its_storage() {
    on_a_window(async |worker| {
        let home = Home::new();
        assert_eq!(home.storage(worker.clone()).ways().await, None);
        fs::create_dir_all(&home.old.data_dir).unwrap();
        let keys = home.old.data_dir.join("keys.json");
        fs::copy(golden().join("old/keys.json"), &keys).unwrap();
        assert_eq!(home.storage(worker.clone()).ways().await, None);
        let home = Home::with_the_old_app();
        let ways = Methods {
            keyring: false,
            recovery: true,
            passphrase: true,
        };
        assert_eq!(home.storage(worker).ways().await, Some(ways));
    });
}

#[test]
fn everything_is_read_and_the_old_app_is_left_as_it_was() {
    on_a_window(async |worker| {
        let home = Home::with_the_old_app();
        let before = home.everything();
        let old = home.storage(worker);
        let (copy, place) = (home.file("arriving.db"), home.file("messages.db"));
        // What a try before this one left.
        fs::write(&copy, "half a copy").unwrap();
        let told = RefCell::new(Vec::new());
        let on_progress = |copied: Copied| told.borrow_mut().push(copied);
        let taken = old
            .read(Some(passphrase()), copy.clone(), key(), on_progress)
            .await
            .unwrap();
        assert!(taken.moved.messages > 80);
        assert_eq!((taken.moved.waiting, taken.moved.unreadable), (5, 0));
        assert!(taken.records.contains_key("snowdrop.settings"));
        let last = *told.borrow().last().unwrap();
        assert_eq!(
            (last.messages, last.of),
            (taken.moved.messages, taken.moved.messages)
        );
        assert!(!place.exists());

        // The one of this app is there, empty, from an earlier start.
        drop(History::open(&place, &key()).unwrap());
        old.finish(copy.clone(), place.clone()).await.unwrap();
        assert!(!copy.exists());
        let mut history = History::open(&place, &key()).unwrap();
        assert!(!history.is_empty().unwrap());
        assert_eq!(history.list_outbox().unwrap().len(), 5);
        assert!(home.everything() == before);
    });
}

#[test]
fn a_try_that_fails_leaves_nothing() {
    on_a_window(async |worker| {
        let home = Home::with_the_old_app();
        let old = home.storage(worker.clone());
        let copy = home.file("arriving.db");
        let refusal = async |with| {
            let done = old.read(with, copy.clone(), key(), |_| ()).await;
            done.unwrap_err().kind
        };
        let wrong = Some(Unlock::Passphrase(Secret::new("not it")));
        assert_eq!(refusal(wrong).await, ErrorKind::AuthFailed);
        assert_eq!(refusal(None).await, ErrorKind::SlotMissing);
        let typo = Some(Unlock::Recovery(Secret::new("abcd")));
        assert_eq!(refusal(typo).await, ErrorKind::RecoveryCodeTypo);
        let runs = InstanceLock::acquire(&home.old.data_dir).unwrap();
        assert_eq!(refusal(Some(passphrase())).await, ErrorKind::AlreadyRunning);
        drop(runs);

        // A newer web app may keep its things in another way.
        let mut databases = home
            .old
            .data_dir
            .join("databases/indexeddb/v1/tauri_localhost_0");
        databases = fs::read_dir(databases)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        fs::write(databases.join("IndexedDB.sqlite3"), "something else").unwrap();
        assert_eq!(refusal(Some(passphrase())).await, ErrorKind::Io);
        let left = fs::read_dir(home.folder.path()).unwrap();
        let left: Vec<_> = left.map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, [".local"]);
    });
}
