//! What is said about the encryption, held against the web's words, and what the settings do.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::rc::Rc;

use common::NOW;
use common::app::{app_of, app_on};
use serde::Deserialize;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::storage::{KeyringKind, LockedBy, Methods, Secret, StorageStatus};
use snowdrop_core::testing::{FakeStorage, TestRuntime};
use snowdrop_view::encryption::{
    NO_MATCH, Purpose, Strength, WhyLocked, is_last_group, judge, new_passphrase_problem,
    passphrase_problem, recovery_groups,
};
use snowdrop_view::settings::encryption::{
    Encryption, Known, how_it_unlocks, passphrase, recovery_key,
};

#[derive(Deserialize)]
struct Case<I, O> {
    input: I,
    output: O,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Judged {
    strength: String,
    problem: Option<String>,
    confirmed: Option<String>,
    other: Option<String>,
}

#[test]
fn a_passphrase_is_judged_as_before() {
    let cases: Vec<Case<String, Judged>> =
        serde_json::from_str(include_str!("golden/passphrases.json")).unwrap();
    assert!(cases.len() > 15);
    let owned = |problem: Option<&str>| problem.map(str::to_owned);
    for Case { input, output } in cases {
        let judged = Judged {
            strength: Strength::of(&input).name().to_owned(),
            problem: owned(passphrase_problem(&input)),
            confirmed: owned(new_passphrase_problem(&input, &input)),
            other: owned(new_passphrase_problem(&input, &format!("{input}x"))),
        };
        assert_eq!(judged, output, "{input:?}");
    }
}

#[test]
fn fields_are_only_judged_once_the_user_was_there() {
    let short = Some("Use at least 8 characters.");
    let of = |purpose, typed, is_tried| {
        let judged = judge(purpose, typed, is_tried);
        (judged.hints, judged.problem)
    };
    assert_eq!(
        of(Purpose::Unlock, ["short", ""], false),
        ([None, None], short)
    );
    assert_eq!(
        of(Purpose::Unlock, ["short", ""], true),
        ([short, None], short)
    );
    assert_eq!(
        of(Purpose::Unlock, ["", ""], true),
        ([None, None], Some("Enter a passphrase."))
    );
    assert_eq!(
        of(Purpose::Unlock, ["long enough", "long"], true),
        ([None, Some(NO_MATCH)], Some(NO_MATCH))
    );
    assert_eq!(
        of(Purpose::Unlock, ["long enough"; 2], true),
        ([None; 2], None)
    );
    // A file is exported once, so everything that is missing is said.
    let missing = Some("Enter a passphrase.");
    assert_eq!(of(Purpose::SetUp, ["", ""], false), ([None; 2], missing));
    assert_eq!(
        of(Purpose::SetUp, ["", ""], true),
        ([missing, None], missing)
    );
    let confirm = Some("Confirm your passphrase.");
    assert_eq!(
        of(Purpose::SetUp, ["long enough", ""], true),
        ([None, confirm], Some(NO_MATCH))
    );
    assert_eq!(of(Purpose::Export, ["", ""], true), ([short, None], short));
    assert_eq!(
        of(Purpose::Export, ["long enough", ""], true),
        ([None, Some(NO_MATCH)], Some(NO_MATCH))
    );
    assert_eq!(
        of(Purpose::Export, ["        "; 2], true),
        ([None; 2], None)
    );
}

#[test]
fn a_recovery_key_comes_in_groups() {
    let cases: Vec<Case<String, Vec<String>>> =
        serde_json::from_str(include_str!("golden/recovery-keys.json")).unwrap();
    for Case { input, output } in cases {
        assert_eq!(recovery_groups(&input), output, "{input:?}");
    }
    assert!(is_last_group(FakeStorage::KEY, " 7k2m "));
    assert!(!is_last_group(FakeStorage::KEY, "7K2"));
    assert!(!is_last_group(FakeStorage::KEY, ""));
    assert!(!is_last_group("", ""));
}

#[derive(Deserialize)]
struct Locked {
    reason: Option<String>,
    open: bool,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Told {
    title: String,
    body: String,
    again: String,
}

#[test]
fn why_it_is_locked_is_told_as_before() {
    let cases: Vec<Case<Locked, Told>> =
        serde_json::from_str(include_str!("golden/locked.json")).unwrap();
    assert_eq!(cases.len(), 10);
    for Case { input, output } in cases {
        let reason = input.reason.as_deref().map(|reason| match reason {
            "keyringUnavailable" => LockedBy::KeyringUnavailable,
            "keyringLocked" => LockedBy::KeyringLocked,
            "keyringSecretMissing" => LockedBy::KeyringSecretMissing,
            "passphraseRequired" => LockedBy::PassphraseRequired,
            other => panic!("{other} is no reason"),
        });
        let WhyLocked { title, body, again } = WhyLocked::of(reason, input.open);
        let told = Told {
            title: title.to_owned(),
            body: body.to_owned(),
            again: again.to_owned(),
        };
        assert_eq!(told, output);
    }
    assert_eq!(NO_MATCH, "That doesn't match.");
}

fn encrypted(time: &TestRuntime) -> (Rc<Snowdrop>, Rc<FakeStorage>) {
    let storage = Rc::new(FakeStorage::default());
    let kept = Rc::clone(&storage);
    let (app, _) = app_on(time, &json!({"spaces":{},"rail":[]}), [], move |parts| {
        parts.storage = Some(kept);
    });
    (app, storage)
}

fn methods(encryption: &Encryption) -> Methods {
    match &*encryption.known.get() {
        Known::Is(status) => status.methods,
        other => panic!("{other:?}"),
    }
}

#[test]
fn without_encryption_there_is_nothing_to_show() {
    let time = TestRuntime::starting_at(NOW);
    let (app, _) = app_of(&time, &json!({"spaces":{},"rail":[]}), []);
    assert!(Encryption::of(&app).is_none());
}

#[test]
fn a_recovery_key_counts_once_it_is_confirmed() {
    let mut time = TestRuntime::starting_at(NOW);
    let (app, storage) = encrypted(&time);
    let encryption = Encryption::of(&app).unwrap();
    assert_eq!(*encryption.known.get(), Known::NotYet);
    time.settle();
    assert!(!methods(&encryption).recovery);

    let key = time.block_on(encryption.create_recovery()).unwrap();
    assert_eq!(key.reveal(), FakeStorage::KEY);
    assert!(!format!("{key:?}").contains("7K2M"));
    assert!(!methods(&encryption).recovery);

    // It can be tried again.
    storage.broken.replace(Some(Error::new(
        ErrorKind::KeysFileCorrupt,
        "/home/someone",
    )));
    let why = time.block_on(encryption.confirm_recovery()).unwrap_err();
    assert_eq!(why, "Snowdrop's key file isn't valid.");
    time.block_on(encryption.confirm_recovery()).unwrap();
    assert!(methods(&encryption).recovery);
    time.block_on(encryption.remove_recovery()).unwrap();
    assert!(!methods(&encryption).recovery);
}

#[test]
fn a_passphrase_and_the_keyring_are_ways_too() {
    let mut time = TestRuntime::starting_at(NOW);
    let (app, storage) = encrypted(&time);
    let encryption = Encryption::of(&app).unwrap();
    time.settle();
    let set = encryption.set_passphrase(Some(Secret::new("a long passphrase")));
    time.block_on(set).unwrap();
    let kept = storage.passphrase.borrow();
    assert_eq!(kept.as_ref().map(Secret::reveal), Some("a long passphrase"));
    drop(kept);
    assert!(methods(&encryption).passphrase);
    time.block_on(encryption.set_passphrase(None)).unwrap();
    assert!(!methods(&encryption).passphrase);
    time.block_on(encryption.enroll_keyring()).unwrap();
}

#[test]
fn a_status_that_cannot_be_read_says_why() {
    let mut time = TestRuntime::starting_at(NOW);
    let (app, storage) = encrypted(&time);
    storage
        .broken
        .replace(Some(Error::new(ErrorKind::Unknown, "secret detail")));
    let encryption = Encryption::of(&app).unwrap();
    time.settle();
    let why = "Snowdrop couldn't complete that.".to_owned();
    assert_eq!(*encryption.known.get(), Known::Failed(why));
}

#[test]
fn what_an_erase_leaves_is_told_and_a_failed_one_changes_nothing() {
    let mut time = TestRuntime::starting_at(NOW);
    let (app, storage) = encrypted(&time);
    let encryption = Encryption::of(&app).unwrap();
    time.settle();
    storage
        .broken
        .replace(Some(Error::new(ErrorKind::KeyringLocked, "")));
    let why = time.block_on(encryption.erase_all()).unwrap_err();
    assert_eq!(why, "The keyring is locked. Unlock it and try again.");
    assert!(app.is_saving());
    storage.stays.replace(vec!["the log".to_owned()]);
    let left = time.block_on(encryption.erase_all()).unwrap();
    assert_eq!(left, ["the log"]);
    assert!(!app.is_saving());
    time.block_on(encryption.restart()).unwrap();
    let asked = storage.take_asked();
    assert_eq!(asked, ["status", "erase all", "erase all", "restart"]);
}

#[test]
fn the_last_way_to_unlock_stays() {
    let of = |keyring, recovery, passphrase| Methods {
        keyring,
        recovery,
        passphrase,
    };
    let way = recovery_key(of(false, true, false));
    assert!(way.is_set && way.is_last);
    assert!(!recovery_key(of(true, true, false)).is_last);
    assert_eq!(
        recovery_key(of(true, false, false)).change,
        "Create recovery key"
    );
    let way = passphrase(of(false, false, true));
    assert!(way.is_last && way.about.starts_with("This is the only way left"));
    assert!(!passphrase(of(false, true, true)).is_last);

    let status = |methods, keyring_kind| StorageStatus {
        methods,
        keyring_kind,
        ..StorageStatus::default()
    };
    let kept = how_it_unlocks(&status(of(true, false, true), KeyringKind::MacKeychain));
    assert_eq!(kept, "Key kept in the macOS Keychain.");
    let asked = how_it_unlocks(&status(of(false, true, true), KeyringKind::default()));
    assert_eq!(asked, "Snowdrop asks for your passphrase at every launch.");
    let session = how_it_unlocks(&status(of(false, true, false), KeyringKind::default()));
    assert!(session.starts_with("Unlocked for this session only"));
}
