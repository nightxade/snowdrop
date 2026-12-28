//! What is said while the connection is not there.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::rc::Rc;

use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::conversation::ConnectionStatus;
use snowdrop_view::banner::{Remedy, Trouble};

fn world() -> (TestRuntime, Rc<Snowdrop>, Rc<FakeBackend>) {
    let time = TestRuntime::starting_at(common::NOW);
    let (app, backend) = common::app::app_of(&time, &json!({"spaces":{},"rail":[]}), []);
    (time, app, backend)
}

fn fail(app: &Snowdrop, kind: ErrorKind, detail: &str) {
    let error = Error::new(kind, detail);
    app.stores
        .session
        .update(|session| session.mark_failed(error));
}

fn link(app: &Snowdrop, status: ConnectionStatus) {
    app.stores
        .session
        .update(|session| session.set_link(status));
}

#[test]
fn nothing_is_said_while_all_is_well_or_nothing_was_there_yet() {
    let (_time, app, _) = world();
    assert_eq!(Trouble::of(&app), None);
    app.stores.session.update(|session| {
        *session = snowdrop_core::stores::session::Session::default();
    });
    assert_eq!(Trouble::of(&app), None);
    link(&app, ConnectionStatus::Connecting);
    assert_eq!(Trouble::of(&app), None);
    // A first connection that fails is told of.
    fail(&app, ErrorKind::Unreachable, "refused");
    assert!(Trouble::of(&app).is_some());
}

#[test]
fn a_failure_is_told_in_plain_words() {
    let (_time, app, backend) = world();
    fail(&app, ErrorKind::Internal, "boom (NullPointerException)");
    let trouble = Trouble::of(&app).unwrap();
    assert!(trouble.says.starts_with("Can't reach the demo backend: "));
    assert!(
        trouble
            .says
            .contains("signal-cli ran into an internal problem")
    );
    assert!(!trouble.says.contains("NullPointer"));
    assert_eq!(trouble.remedy, Some(Remedy::Retry));

    backend.kind.set("signal-cli");
    fail(&app, ErrorKind::ConnectionLost, "gave up");
    let says = || Trouble::of(&app).unwrap().says;
    assert_eq!(says(), "Lost the connection to the signal-cli daemon.");
    app.stores.session.update(|session| session.retrying = true);
    assert_eq!(
        says(),
        "Lost the connection to the signal-cli daemon. Retrying automatically."
    );
}

#[test]
fn it_says_what_the_app_does_about_it() {
    let (_time, app, _) = world();
    link(&app, ConnectionStatus::Offline);
    let trouble = Trouble::of(&app).unwrap();
    assert_eq!(
        trouble.says,
        "You're offline. A message that fails to send can be retried once the demo backend is back."
    );
    assert_eq!(trouble.remedy, Some(Remedy::Retry));
    link(&app, ConnectionStatus::Connecting);
    let trouble = Trouble::of(&app).unwrap();
    assert_eq!(trouble.says, "Reconnecting to the demo backend…");
    assert_eq!(trouble.remedy, None);
    link(&app, ConnectionStatus::Online);
    assert_eq!(Trouble::of(&app), None);
}

#[test]
fn an_account_that_was_refused_can_be_linked_again() {
    let (_time, app, backend) = world();
    fail(&app, ErrorKind::AccountRefused, "");
    assert_eq!(Trouble::of(&app).unwrap().remedy, Some(Remedy::Retry));
    backend.relinkable.set(true);
    let trouble = Trouble::of(&app).unwrap();
    assert_eq!(trouble.remedy, Some(Remedy::LinkAgain));
    assert!(trouble.says.starts_with("Signal no longer accepts"));
    // The app closed the connection itself.
    link(&app, ConnectionStatus::Offline);
    assert_eq!(Trouble::of(&app).unwrap(), trouble);
}
