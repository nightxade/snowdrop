//! What the settings do about the encryption, on made-up storage.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::Cell;

use common::{demo_with, nth, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TITLE: &str = ".modal-header .title";
const FIELDS: &str = ".modal .field .";

fn key(app: &App<'_>, key: Key) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

/// Presses the button that says so, once it stands still.
fn press(app: &mut App<'_>, within: &str, label: &str) {
    let selector = format!("{within} .button .");
    let is_it = |node: &&Node| node.text.as_deref() == Some(label) && node.enabled;
    let before = Cell::new(None);
    let all = app.wait_until(&selector, |all| {
        let now = all.iter().find(is_it).map(|node| (node.x, node.y));
        now.is_some() && before.replace(now) == now
    });
    let button = all.iter().find(is_it).unwrap();
    app.click_on(button, Button::Left).unwrap();
}

fn asked(app: &mut App<'_>, title: &str) {
    app.wait_until(TITLE, |all| texts(all) == [title]);
}

fn closed(app: &mut App<'_>) {
    app.wait_until(".modal", <[Node]>::is_empty);
}

fn says(app: &mut App<'_>, selector: &str, what: &str) {
    app.wait_until(selector, |all| texts(all).contains(&what));
}

fn typed(app: &mut App<'_>, at: usize, text: &str) {
    app.wait_until(FIELDS, nth(at, |field| field.focused));
    app.display.type_text(text).unwrap();
    app.wait_until(FIELDS, nth(at, |field| field.text.as_deref() == Some(text)));
}

fn privacy<'a>(display: &'a Display, arguments: &[&str]) -> App<'a> {
    let mut app = demo_with(display, arguments);
    display.key(',', Modifiers::CTRL).unwrap();
    app.wait_for(".settings");
    let items = app.find(".settings-item .").unwrap();
    let is_it = |node: &&Node| node.text.as_deref() == Some("Privacy & security");
    let item = items.iter().find(is_it).unwrap();
    app.click_on(item, Button::Left).unwrap();
    says(&mut app, ".setting-heading", "Recovery key");
    app
}

#[test]
fn a_recovery_key_is_made_proven_and_removed() {
    let display = Display::start(1200, 1000).unwrap();
    let mut app = privacy(&display, &["encrypted"]);
    picture(&mut app, "encryption.png");
    press(&mut app, ".setting-section", "Create recovery key");
    asked(&mut app, "Your recovery key");
    app.wait_until(FIELDS, nth(0, |field| field.focused));
    picture(&mut app, "encryption-key.png");

    // It is not lost by accident.
    key(&app, Key::ESCAPE);
    app.wait_for(".modal .error");
    display.type_text("wxyz").unwrap();
    key(&app, Key::ENTER);
    says(
        &mut app,
        ".modal .hint",
        "That doesn't match the last group.",
    );
    picture(&mut app, "encryption-key-stays.png");
    display.key('a', Modifiers::CTRL).unwrap();
    typed(&mut app, 0, "7k2m");
    key(&app, Key::ENTER);
    closed(&mut app);
    says(&mut app, ".setting-section .button .", "Replace…");
    app.wait_until(".setting-reminder", <[Node]>::is_empty);

    press(&mut app, ".setting-section", "Replace…");
    asked(&mut app, "Replace recovery key?");
    press(&mut app, ".modal", "Create new key");
    asked(&mut app, "Your recovery key");
    typed(&mut app, 0, "7K2M");
    press(&mut app, ".modal", "Confirm");
    closed(&mut app);

    press(&mut app, ".setting-section", "Remove…");
    asked(&mut app, "Remove recovery key?");
    press(&mut app, ".modal", "Remove");
    closed(&mut app);
    says(
        &mut app,
        ".setting-section .button .",
        "Create recovery key",
    );
    let is_there = |node: &Node| node.focused;
    app.wait_until(".setting-section .button", |all| all.iter().any(is_there));
}

#[test]
fn a_passphrase_is_typed_twice() {
    let display = Display::start(1200, 1000).unwrap();
    let mut app = privacy(&display, &["encrypted"]);
    press(&mut app, ".setting-section", "Add passphrase");
    asked(&mut app, "Add a passphrase");
    app.wait_until(FIELDS, nth(0, |field| field.focused));
    display.type_text("short").unwrap();
    says(&mut app, ".strength .", "Weak passphrase");
    key(&app, Key::TAB);
    says(&mut app, ".modal .hint", "Use at least 8 characters.");
    picture(&mut app, "encryption-passphrase-short.png");
    app.display.key(Key::TAB, Modifiers::SHIFT).unwrap();
    app.wait_until(FIELDS, nth(0, |field| field.focused));
    // Coming back selects what is there.
    display.type_text("a longer one now").unwrap();
    says(&mut app, ".strength .", "Good passphrase");
    key(&app, Key::TAB);
    app.wait_until(FIELDS, nth(1, |field| field.focused));
    display.type_text("a longer").unwrap();
    says(&mut app, ".modal .hint", "That doesn't match.");
    display.type_text(" one now").unwrap();
    app.wait_until(".modal .hint", <[Node]>::is_empty);
    picture(&mut app, "encryption-passphrase.png");
    key(&app, Key::ENTER);
    closed(&mut app);
    says(&mut app, ".setting-section .button .", "Change…");

    press(&mut app, ".setting-section", "Re-save");
    says(&mut app, ".setting-note .", "Saved.");
    picture(&mut app, "encryption-both.png");
}

#[test]
fn erasing_takes_the_word_and_tells_what_is_left() {
    let display = Display::start(1200, 1000).unwrap();
    let mut app = privacy(&display, &["encrypted", "stubborn"]);
    press(&mut app, ".setting-section", "Erase…");
    asked(&mut app, "Erase all local data?");
    let is_off = |label: &str, node: &Node| node.text.as_deref() == Some(label) && !node.enabled;
    app.wait_until(".modal .button .", |all| {
        all.iter().any(|node| is_off("Erase and restart", node))
    });
    picture(&mut app, "encryption-erase.png");
    typed(&mut app, 0, "ERASE");
    press(&mut app, ".modal", "Erase and restart");
    asked(&mut app, "Restart Snowdrop to finish");
    app.wait_for(".not-deleted");
    picture(&mut app, "encryption-erased.png");
    // There is no way back.
    key(&app, Key::ESCAPE);
    press(&mut app, ".modal", "Restart Snowdrop");
    app.wait_for(".modal .data-spinning");
    asked(&mut app, "Restart Snowdrop to finish");
}
