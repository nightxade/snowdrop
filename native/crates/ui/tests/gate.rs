//! Protecting and unlocking the data before the app is there.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{nth, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

/// The demo, on one of the screens before it.
fn start<'a>(display: &'a Display, arguments: &[&str], title: &str) -> App<'a> {
    let mut app = common::start(display, arguments);
    app.wait_until(".first-title", |all| texts(all) == [title]);
    app
}

fn press(app: &mut App<'_>, label: &str) {
    let of = |all: &[Node]| {
        let found = all.iter().find(|one| one.text.as_deref() == Some(label));
        found.cloned()
    };
    let all = app.wait_until(".button .", |all| of(all).is_some());
    app.click_on(&of(&all).unwrap(), Button::Left).unwrap();
}

fn is_in(app: &mut App<'_>) {
    app.wait_for(".demo-ready");
    app.wait_for(".demo-gate-gone");
}

#[test]
fn a_keyring_keeps_the_key_and_a_recovery_key_is_saved() {
    let display = Display::start(1100, 900).unwrap();
    let mut app = start(&display, &["new"], "Protect your data");
    app.wait_until(".first-method .button", |all| all.iter().any(|b| b.focused));
    picture(&mut app, "gate-new.png");
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".first-title", |all| {
        texts(all) == ["Create a recovery key?"]
    });
    app.wait_until(".first-actions .button", nth(0, |one| one.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_for(".recovery-key");
    picture(&mut app, "gate-key.png");
    display.type_text("0000").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".recovery .", |all| {
        texts(all).contains(&"That doesn't match the last group.")
    });
    display.key('a', Modifiers::CTRL).unwrap();
    display.type_text("7k2m").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    is_in(&mut app);
}

#[test]
fn a_passphrase_does_where_there_is_no_keyring() {
    let display = Display::start(1100, 900).unwrap();
    let mut app = start(&display, &["new-no-keyring"], "Protect your data");
    app.wait_until(".passphrase .field .", nth(0, |one| one.focused));
    display.type_text("a long passphrase").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".passphrase .", |all| {
        texts(all).contains(&"Confirm your passphrase.")
    });
    picture(&mut app, "gate-passphrase.png");
    display.key(Key::TAB, Modifiers::NONE).unwrap();
    display.type_text("a long passphrase").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".first-title", |all| {
        texts(all) == ["Create a recovery key?"]
    });
    press(&mut app, "Skip for now");
    is_in(&mut app);
}

#[test]
fn locked_data_opens_with_the_passphrase() {
    let display = Display::start(1100, 900).unwrap();
    let mut app = start(&display, &["locked"], "Your keyring is locked");
    app.wait_until(".first-fields .field .", nth(0, |one| one.focused));
    app.wait_until(
        ".first-remember",
        nth(0, |one| {
            one.classes.iter().any(|class| class == "data-checked")
        }),
    );
    picture(&mut app, "gate-locked.png");
    display.type_text("not it").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".first-error", |all| !all.is_empty());

    let choices = app.find(".segment .").unwrap();
    let other = choices
        .iter()
        .find(|one| one.text.as_deref() == Some("Passphrase"));
    app.click_on(other.unwrap(), Button::Left).unwrap();
    app.wait_until(".first-error", <[Node]>::is_empty);
    app.click(".first-fields .field").unwrap();
    app.wait_until(".first-fields .field .", nth(0, |one| one.focused));
    display.type_text("open sesame").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    is_in(&mut app);
}

#[test]
fn data_that_cannot_be_opened_is_given_up() {
    let display = Display::start(1100, 900).unwrap();
    let title = "Your keyring doesn’t have Snowdrop’s key";
    let mut app = start(&display, &["lost", "stubborn"], title);
    app.wait_until(".first-actions .button", nth(0, |one| one.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".modal .field .", |all| all.iter().any(|one| one.focused));
    picture(&mut app, "gate-fresh.png");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    app.wait_until(".first-actions .button", nth(0, |one| one.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".modal .field .", |all| all.iter().any(|one| one.focused));
    display.type_text("ERASE").unwrap();
    app.wait_until(".modal-footer .button", |all| all.iter().all(|b| b.enabled));
    press(&mut app, "Erase and start fresh");
    app.wait_until(".first-title", |all| {
        texts(all) == ["Restart Snowdrop to finish"]
    });
    app.wait_until(".not-deleted .", |all| {
        texts(all)
            .iter()
            .any(|one| one.contains("permission denied"))
    });
    picture(&mut app, "gate-restart.png");
}

#[test]
fn a_second_snowdrop_says_so() {
    let display = Display::start(1100, 900).unwrap();
    let mut app = start(&display, &["second"], "Snowdrop is already open");
    app.wait_until(".first-actions .button", nth(0, |one| one.focused));
    picture(&mut app, "gate-second.png");
}
