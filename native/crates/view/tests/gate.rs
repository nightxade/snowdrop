//! Setting the storage up, unlocking it, and what happens when that does not work.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::old_app::{Brought, Copied};
use snowdrop_core::storage::{
    LockedBy, Methods, Secret, StorageState, StorageStatus, Unlock, Unusable,
};
use snowdrop_core::testing::{FakeOldApp, FakeStorage, TestRuntime};
use snowdrop_view::gate::{Gate, Keyring, NotBrought, Offer, Screen};

struct Fixture {
    time: TestRuntime,
    storage: Rc<FakeStorage>,
    gate: Gate,
    /// The app does not open, once.
    broken: Rc<RefCell<Option<Error>>>,
}

fn at(state: StorageState) -> Fixture {
    let time = TestRuntime::starting_at(0);
    let storage = Rc::new(FakeStorage::default());
    let status = storage.status.get();
    storage.status.set(StorageStatus {
        state,
        methods: Methods::default(),
        ..status
    });
    let broken: Rc<RefCell<Option<Error>>> = Rc::default();
    let breaks = Rc::clone(&broken);
    let gate = Gate::new(time.runtime.clone(), Rc::clone(&storage) as _, move || {
        let failed = breaks.take();
        Box::pin(async move { failed.map_or(Ok(()), Err) })
    });
    Fixture {
        time,
        storage,
        gate,
        broken,
    }
}

impl Fixture {
    fn screen(&self) -> Screen {
        self.gate.screen().get().clone()
    }

    fn begin(&mut self) {
        self.time.block_on(self.gate.begin());
    }

    fn unlock_with(&self, methods: Methods) {
        let status = self.storage.status.get();
        self.storage.status.set(StorageStatus { methods, ..status });
    }
}

#[test]
fn storage_the_keyring_opened_shows_nothing_of_itself() {
    let mut f = at(StorageState::Unlocked);
    assert_eq!(f.screen(), Screen::Wait);
    f.begin();
    assert_eq!(f.screen(), Screen::Open);
}

#[test]
fn each_state_has_its_screen() {
    for (state, screen) in [
        (
            StorageState::Unavailable(Unusable::AlreadyRunning),
            Screen::Unusable(Unusable::AlreadyRunning),
        ),
        (StorageState::Over, Screen::Restart(Vec::new())),
    ] {
        let mut f = at(state);
        f.begin();
        assert_eq!(f.screen(), screen);
    }
    let mut f = at(StorageState::NeedsSetup);
    f.begin();
    assert_eq!(f.screen(), Screen::SetUp(f.storage.status.get()));
    let mut f = at(StorageState::Locked(LockedBy::KeyringLocked));
    f.begin();
    assert_eq!(f.screen(), Screen::Locked(f.storage.status.get()));
}

#[test]
fn a_first_start_sets_up_and_offers_a_recovery_key() {
    let mut f = at(StorageState::NeedsSetup);
    f.begin();
    f.time.block_on(f.gate.set_up(None)).unwrap();
    assert_eq!(f.screen(), Screen::OfferRecovery);
    assert!(f.storage.status.get().methods.keyring);

    let key = f.time.block_on(f.gate.create_recovery()).unwrap();
    assert_eq!(key.reveal(), FakeStorage::KEY);
    assert!(!f.storage.status.get().methods.recovery);
    f.time.block_on(f.gate.confirm_recovery()).unwrap();
    assert!(f.storage.status.get().methods.recovery);
    assert_eq!(f.screen(), Screen::Open);
}

#[test]
fn a_recovery_key_can_wait() {
    let mut f = at(StorageState::NeedsSetup);
    f.begin();
    let passphrase = Secret::new("a long passphrase");
    f.time.block_on(f.gate.set_up(Some(passphrase))).unwrap();
    assert!(f.storage.status.get().methods.passphrase);
    f.time.block_on(f.gate.skip_recovery());
    assert_eq!(f.screen(), Screen::Open);
    assert!(!f.storage.status.get().methods.recovery);
}

#[test]
fn what_goes_wrong_is_said_where_it_happened() {
    let mut f = at(StorageState::NeedsSetup);
    f.begin();
    let refused = Error::new(ErrorKind::Io, "the disk is full");
    f.storage.broken.replace(Some(refused));
    let why = f.time.block_on(f.gate.set_up(None)).unwrap_err();
    assert_eq!(why, "the disk is full");
    assert!(matches!(f.screen(), Screen::SetUp(_)));
}

#[test]
fn a_keyring_that_does_not_answer_is_given_up_but_may_still_come() {
    let mut f = at(StorageState::NeedsSetup);
    let answer = f.storage.keyring.held();
    f.time.runtime.spawn(f.gate.look_for_keyring()).detach();
    f.time.advance(Duration::from_secs(9));
    assert_eq!(*f.gate.keyring().get(), Keyring::Looking);
    f.time.advance(Duration::from_secs(1));
    assert_eq!(*f.gate.keyring().get(), Keyring::Unknown);
    answer.send(Ok(true)).unwrap();
    f.time.settle();
    assert_eq!(*f.gate.keyring().get(), Keyring::There);
}

#[test]
fn a_wrong_key_leaves_it_locked_and_the_right_one_opens() {
    let mut f = at(StorageState::Locked(LockedBy::KeyringSecretMissing));
    f.unlock_with(Methods {
        recovery: true,
        ..Methods::default()
    });
    f.begin();
    let wrong = Unlock::Recovery(Secret::new("0000"));
    let why = f.time.block_on(f.gate.unlock(wrong, true)).unwrap_err();
    assert!(!why.is_empty());
    assert!(matches!(f.screen(), Screen::Locked(_)));

    let right = Unlock::Recovery(Secret::new(FakeStorage::KEY));
    f.time.block_on(f.gate.unlock(right, true)).unwrap();
    assert_eq!(f.screen(), Screen::Open);
    assert!(f.storage.status.get().methods.keyring);
}

#[test]
fn trying_again_finds_a_keyring_that_was_unlocked_meanwhile() {
    let mut f = at(StorageState::Locked(LockedBy::KeyringLocked));
    f.begin();
    let status = f.storage.status.get();
    f.storage.status.set(StorageStatus {
        state: StorageState::Unlocked,
        ..status
    });
    f.time.block_on(f.gate.check()).unwrap();
    assert_eq!(f.screen(), Screen::Open);
}

#[test]
fn an_app_that_does_not_open_can_be_tried_again() {
    let mut f = at(StorageState::Unlocked);
    let failed = Error::new(ErrorKind::Io, "the disk is full");
    f.broken.replace(Some(failed));
    f.begin();
    assert_eq!(f.screen(), Screen::Failed("the disk is full".to_owned()));
    f.begin();
    assert_eq!(f.screen(), Screen::Open);
}

#[test]
fn starting_fresh_restarts_at_once_unless_something_is_left() {
    let mut f = at(StorageState::Locked(LockedBy::KeyringSecretMissing));
    f.begin();
    f.storage.take_asked();
    f.time.block_on(f.gate.start_fresh()).unwrap();
    assert_eq!(f.storage.take_asked(), ["erase all", "restart"]);

    let mut f = at(StorageState::Locked(LockedBy::KeyringSecretMissing));
    f.begin();
    f.storage.take_asked();
    let left = vec!["~/vault: Permission denied".to_owned()];
    f.storage.stays.replace(left.clone());
    f.time.block_on(f.gate.start_fresh()).unwrap();
    assert_eq!(f.storage.take_asked(), ["erase all"]);
    assert_eq!(f.screen(), Screen::Restart(left));
    f.time.block_on(f.gate.restart()).unwrap();
    assert_eq!(f.storage.take_asked(), ["restart"]);
}

#[test]
fn what_costs_no_data_is_offered_first() {
    let offer = |by, methods| {
        Offer::of(&StorageStatus {
            state: StorageState::Locked(by),
            methods,
            ..StorageStatus::default()
        })
    };
    let none = Methods::default();
    let recovery = Methods {
        recovery: true,
        ..none
    };
    for by in [LockedBy::KeyringLocked, LockedBy::KeyringUnavailable] {
        assert_eq!(offer(by, none), Offer::TryAgain);
        assert_eq!(offer(by, recovery), Offer::Unlock);
    }
    let gone = offer(LockedBy::KeyringSecretMissing, none);
    assert_eq!(gone, Offer::StartFresh { or_again: true });
    let nothing = offer(LockedBy::PassphraseRequired, none);
    assert_eq!(nothing, Offer::StartFresh { or_again: false });
}

const WAYS: Methods = Methods {
    keyring: true,
    recovery: false,
    passphrase: true,
};

/// Open storage, and another app with chats.
fn with_old_app() -> (Fixture, Rc<FakeOldApp>) {
    let mut f = at(StorageState::Unlocked);
    let old = Rc::new(FakeOldApp::default());
    old.ways.set(Some(WAYS));
    old.brought.set(Brought {
        messages: 12,
        ..Brought::default()
    });
    f.gate = f.gate.clone().offering(Rc::clone(&old) as _);
    f.begin();
    (f, old)
}

fn typed(text: &str) -> Unlock {
    Unlock::Passphrase(Secret::new(text))
}

#[test]
fn without_another_app_to_take_over_from_nothing_is_offered() {
    let (f, old) = (at(StorageState::Unlocked), Rc::new(FakeOldApp::default()));
    let mut f = Fixture {
        gate: f.gate.clone().offering(old as _),
        ..f
    };
    f.begin();
    assert_eq!(f.screen(), Screen::Open);
}

#[test]
fn what_another_app_has_is_brought_over_before_this_one_opens() {
    let (mut f, old) = with_old_app();
    assert_eq!(f.screen(), Screen::BringOver(WAYS));
    f.time.block_on(f.gate.bring_over(WAYS, None)).unwrap();
    assert_eq!(f.screen(), Screen::BroughtOver(old.brought.get()));
    let all = Copied {
        messages: 12,
        of: 12,
    };
    assert_eq!(*f.gate.copied().get(), all);
    f.time.block_on(f.gate.go_on());
    assert_eq!(f.screen(), Screen::Open);
    // They did not go without it.
    assert!(!old.is_left.get());
}

#[test]
fn the_user_can_go_without_it() {
    let (mut f, old) = with_old_app();
    f.time.block_on(f.gate.go_on());
    assert_eq!(f.screen(), Screen::Open);
    assert!(old.is_left.get());
}

#[test]
fn the_user_is_asked_for_what_the_keyring_does_not_give() {
    let (mut f, old) = with_old_app();
    let refused = Error::new(ErrorKind::KeyringSecretMissing, "");
    old.broken.replace(Some(refused.clone()));
    let why = f.time.block_on(f.gate.bring_over(WAYS, None));
    assert_eq!(why, Err(NotBrought::AskForSecret));
    assert_eq!(f.screen(), Screen::BringOver(WAYS));
    let why = f
        .time
        .block_on(f.gate.bring_over(WAYS, Some(typed("wrong"))));
    let said = NotBrought::Because("That didn't match.".to_owned());
    assert_eq!(why, Err(said));
    let right = Some(typed(FakeOldApp::SECRET));
    f.time.block_on(f.gate.bring_over(WAYS, right)).unwrap();
    assert_eq!(f.screen(), Screen::BroughtOver(old.brought.get()));

    // Where nothing else opens it there is nothing to ask for.
    let (mut f, old) = with_old_app();
    old.broken.replace(Some(refused));
    let only_keyring = Methods {
        passphrase: false,
        ..WAYS
    };
    let why = f.time.block_on(f.gate.bring_over(only_keyring, None));
    assert!(matches!(why, Err(NotBrought::Because(_))));
}

#[test]
fn while_the_other_app_runs_it_says_which_one_to_quit() {
    let (mut f, old) = with_old_app();
    let runs = Error::new(ErrorKind::AlreadyRunning, "");
    old.broken.replace(Some(runs));
    let Err(NotBrought::Because(why)) = f.time.block_on(f.gate.bring_over(WAYS, None)) else {
        panic!("it can't be read while it runs")
    };
    assert!(why.starts_with("The other Snowdrop is still open."));
    f.time.block_on(f.gate.bring_over(WAYS, None)).unwrap();
}
