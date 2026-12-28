//! Linking this computer to a phone, for the first time and again.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::rc::Rc;

use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, Linked};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_view::linking::{Linking, Step};

struct World {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    linking: Linking,
}

impl World {
    fn new(is_again: bool) -> Self {
        let time = TestRuntime::starting_at(common::NOW);
        let spaces = json!({"spaces":{},"rail":[]});
        let (app, backend) = common::app::app_of(&time, &spaces, [Feature::DeviceLinking]);
        app.stores.ui.update(|ui| ui.set_relinking(is_again));
        let linking = Linking::new(&app, is_again);
        backend.take_asked();
        Self {
            time,
            app,
            backend,
            linking,
        }
    }

    fn start(&mut self) {
        self.linking.start();
        self.time.settle();
    }

    fn step(&self) -> Step {
        self.linking.state().get().step.clone()
    }

    fn name(&self) -> String {
        self.linking.state().get().name.clone()
    }

    /// Whether the app went on to connect.
    fn is_connected(&self) -> bool {
        self.backend.take_asked().iter().any(|one| one == "connect")
    }
}

fn linked(warning: Option<&str>) -> Linked {
    Linked {
        account: common::me().id,
        history_warning: warning.map(str::to_owned),
    }
}

fn failure(kind: ErrorKind, detail: &str) -> Error {
    Error::new(kind, detail)
}

#[test]
fn the_app_connects_once_the_phone_agreed() {
    let mut w = World::new(false);
    let scanned = w.backend.linked.held();
    assert_eq!((w.step(), w.name().as_str()), (Step::Naming, "Snowdrop"));
    w.linking.rename("  Desk ");
    w.start();
    assert_eq!(
        w.step(),
        Step::Waiting("sgnl://linkdevice?uuid=fake".to_owned())
    );
    assert_eq!(
        w.backend.take_asked(),
        ["start link", "finish link as Desk"]
    );
    // Nothing changes the name while the phone is about to see it.
    w.linking.rename("Other");
    w.linking.start();
    assert_eq!(w.name(), "Desk");
    scanned.send(Ok(linked(None))).unwrap();
    w.time.settle();
    assert_eq!(w.step(), Step::Linked(None));
    assert!(w.is_connected());
}

#[test]
fn a_name_is_there_and_not_too_long() {
    let mut w = World::new(false);
    w.linking.rename("   ");
    w.start();
    assert_eq!(w.step(), Step::Naming);
    w.linking.rename(&"x".repeat(60));
    assert_eq!(w.name().len(), 50);
    // One that takes two places does not fit in the last.
    w.linking.rename(&format!("{}🌷", "x".repeat(49)));
    assert_eq!(w.name().len(), 49);
}

#[test]
fn a_connection_that_can_not_link_is_left_alone() {
    let mut w = World::new(false);
    w.backend.features.set([].into_iter().collect());
    assert!(!w.linking.is_possible());
    w.start();
    assert_eq!((w.step(), w.backend.take_asked().len()), (Step::Naming, 0));
}

#[test]
fn going_back_to_the_name_gives_the_code_up() {
    let mut w = World::new(false);
    let scanned = w.backend.linked.held();
    w.start();
    w.linking.edit();
    w.time.settle();
    assert_eq!(w.step(), Step::Naming);
    assert!(scanned.is_canceled());
    w.start();
    assert_eq!(w.step(), Step::Linked(None));
}

#[test]
fn leaving_the_screen_gives_the_code_up() {
    let mut w = World::new(false);
    let scanned = w.backend.linked.held();
    w.start();
    drop(w.linking);
    w.time.settle();
    assert!(scanned.is_canceled());
}

#[test]
fn a_code_nobody_scanned_ran_out() {
    let mut w = World::new(false);
    for error in [
        failure(ErrorKind::Timeout, ""),
        failure(ErrorKind::Internal, "Link request timed out"),
        failure(ErrorKind::Internal, "The code EXPIRED"),
    ] {
        w.backend.linked.once(Err(error));
        w.start();
        assert!(matches!(
            w.step(),
            Step::Failed {
                has_expired: true,
                is_other_account: false,
                ..
            }
        ));
    }
    // There was no code yet that could have.
    w.backend
        .link_code
        .once(Err(failure(ErrorKind::Timeout, "")));
    w.start();
    let Step::Failed {
        why, has_expired, ..
    } = w.step()
    else {
        panic!("it failed")
    };
    assert!(!has_expired && !why.is_empty());
    // Another name can be given for the next try.
    w.linking.rename("Desk");
    w.start();
    assert_eq!(w.step(), Step::Linked(None));
}

#[test]
fn what_went_wrong_with_the_history_is_read_first() {
    let mut w = World::new(false);
    let warning = "The history did not come over.";
    w.backend.linked.once(Ok(linked(Some(warning))));
    w.start();
    assert_eq!(w.step(), Step::Linked(Some(warning.to_owned())));
    assert!(!w.is_connected());
    w.linking.go_on();
    w.time.settle();
    assert!(w.is_connected());
}

#[test]
fn an_account_is_linked_again() {
    let mut w = World::new(true);
    w.start();
    assert!(!w.app.stores.ui.get().relinking());
    let asked = w.backend.take_asked();
    assert_eq!(asked[..2], ["start relink", "finish relink as Snowdrop"]);
    assert!(asked.contains(&"connect".to_owned()));
}

#[test]
fn another_account_is_refused() {
    let mut w = World::new(true);
    let error = failure(ErrorKind::WrongAccount, "");
    w.backend.linked.once(Err(error));
    w.start();
    let Step::Failed {
        why,
        has_expired: false,
        is_other_account: true,
    } = w.step()
    else {
        panic!("it is another account")
    };
    assert!(why.starts_with("That phone is on a different Signal account."));
    assert!(w.app.stores.ui.get().relinking());
}

#[test]
fn giving_up_leaves_all_as_it_was() {
    let mut w = World::new(true);
    let _scanned = w.backend.linked.held();
    w.start();
    w.backend.take_asked();
    w.linking.give_up();
    w.time.settle();
    assert!(!w.app.stores.ui.get().relinking());
    assert_eq!(w.backend.take_asked(), ["cancel relink"]);
}

#[test]
fn a_new_link_that_is_in_use_already_is_used_though_nobody_waits_for_it() {
    let mut w = World::new(true);
    let scanned = w.backend.linked.held();
    w.start();
    w.linking.edit();
    drop(w.linking.clone());
    w.time.settle();
    scanned.send(Ok(linked(None))).unwrap();
    w.time.settle();
    assert!(w.is_connected());
    assert!(!w.app.stores.ui.get().relinking());
}

#[test]
fn a_phone_nobody_holds_up_does_not_keep_the_app() {
    let mut w = World::new(true);
    let scanned = w.backend.linked.held();
    w.start();
    let app = Rc::clone(&w.app);
    w.time.block_on(async move { app.close().await });
    w.time.settle();
    assert!(scanned.is_canceled());
}
