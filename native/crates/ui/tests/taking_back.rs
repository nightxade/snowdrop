//! Messages that are deleted or changed: with the keys, while they are on their way, and on
//! another device while the user is at them.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::time::Duration;

use common::{
    COMPOSER, CURRENT, EDITOR, PENDING, WORDS, demo, demo_with, ends_with, focused, key, open,
    texts,
};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const DELETED: &str = ".message-row .deleted";
const QUESTION: &str = ".modal";

fn send(app: &mut App<'_>, text: &str) {
    app.click(COMPOSER).unwrap();
    app.display.type_text(text).unwrap();
    key(app, Key::ENTER);
    app.wait_until(WORDS, ends_with(text));
    app.wait_until(PENDING, <[Node]>::is_empty);
}

/// Long enough for what must not happen.
fn a_while(app: &mut App<'_>) {
    app.pass(Duration::from_millis(500));
}

#[test]
fn with_both_keys_held_a_message_goes_without_a_question() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    let before = app.find(DELETED).unwrap().len();
    send(&mut app, "first");
    send(&mut app, "second");
    let words = app.find(WORDS).unwrap();
    app.click_on(&words[words.len() - 2], Button::Left).unwrap();
    app.wait_until(CURRENT, focused);
    app.hover(COMPOSER).unwrap();
    display
        .key(Key::DELETE, Modifiers::CTRL | Modifiers::SHIFT)
        .unwrap();
    app.wait_until(DELETED, |all| all.len() == before + 1);
    assert_eq!(app.find(QUESTION).unwrap(), []);
    app.wait_until(WORDS, |all| {
        texts(all).contains(&"second") && !texts(all).contains(&"first")
    });
}

#[test]
fn shift_alone_asks_and_backspace_does_nothing() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    let before = app.find(DELETED).unwrap().len();
    send(&mut app, "keep me");
    key(&app, Key::ESCAPE);
    app.wait_until(CURRENT, focused);
    key(&app, Key::BACKSPACE);
    a_while(&mut app);
    assert_eq!(app.find(QUESTION).unwrap(), []);
    display.key(Key::DELETE, Modifiers::SHIFT).unwrap();
    app.wait_for(QUESTION);
    key(&app, Key::ESCAPE);
    app.wait_until(QUESTION, <[Node]>::is_empty);
    app.wait_until(CURRENT, focused);
    assert_eq!(app.find(DELETED).unwrap().len(), before);
    display
        .key(Key::DELETE, Modifiers::CTRL | Modifiers::SHIFT)
        .unwrap();
    app.wait_until(DELETED, |all| all.len() == before + 1);
    assert_eq!(app.find(QUESTION).unwrap(), []);
}

#[test]
fn the_editor_goes_with_a_message_that_another_device_deletes() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    let before = app.find(DELETED).unwrap().len();
    send(&mut app, "about to vanish");
    key(&app, Key::UP);
    app.wait_until(EDITOR, focused);
    display.type_text(" and more").unwrap();
    app.happens(&json!({"what": "deleted", "chat": "dm-priya", "text": "about to vanish"}));
    app.wait_until(EDITOR, <[Node]>::is_empty);
    app.wait_until(".toast .title", |all| {
        texts(all).contains(&"This message was deleted")
    });
    assert_eq!(app.find(DELETED).unwrap().len(), before + 1);
    app.wait_until(CURRENT, focused);
    a_while(&mut app);
    app.wait_until(CURRENT, focused);
}

#[test]
fn a_message_that_is_deleted_on_its_way_is_not_asked_about_when_it_fails() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    app.happens(&json!({"what": "slow", "call": "send", "ms": 1500}));
    open(&mut app, "Annika Moreau");
    let before = app.find(DELETED).unwrap().len();
    app.click(COMPOSER).unwrap();
    display.type_text("never mind").unwrap();
    key(&app, Key::ENTER);
    app.wait_until(PENDING, |rows| rows.len() == 1);
    key(&app, Key::ESCAPE);
    app.wait_until(CURRENT, focused);
    display
        .key(Key::DELETE, Modifiers::CTRL | Modifiers::SHIFT)
        .unwrap();
    app.wait_until(DELETED, |all| all.len() == before + 1);
    // It fails in the meantime.
    app.pass(Duration::from_millis(2300));
    assert_eq!(app.find(QUESTION).unwrap(), []);
    assert_eq!(app.find(".message-failed").unwrap(), []);
}

#[test]
fn an_edit_ends_where_the_user_writes_and_can_begin_again() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    send(&mut app, "one two");
    for _ in 0..2 {
        key(&app, Key::UP);
        app.wait_until(EDITOR, focused);
        key(&app, Key::ESCAPE);
        app.wait_until(EDITOR, <[Node]>::is_empty);
        app.wait_until(COMPOSER, focused);
    }
    key(&app, Key::UP);
    app.wait_until(EDITOR, focused);
    display.type_text(" three").unwrap();
    key(&app, Key::ENTER);
    app.wait_until(EDITOR, <[Node]>::is_empty);
    app.wait_until(COMPOSER, focused);
    app.wait_until(WORDS, |all| {
        texts(all).last().unwrap().starts_with("one two three")
    });
}

#[test]
fn an_open_edit_waits_in_its_chat_with_what_was_typed() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    send(&mut app, "as it was");
    key(&app, Key::UP);
    app.wait_until(EDITOR, focused);
    display.type_text(" and will be").unwrap();
    let kept = |all: &[Node]| texts(all) == ["as it was and will be"];
    app.wait_until(EDITOR, kept);
    open(&mut app, "Ines Okafor");
    app.wait_until(EDITOR, <[Node]>::is_empty);
    open(&mut app, "Priya Castellan");
    app.wait_until(EDITOR, kept);
    // Up in the composer goes back into it, and does not begin anew.
    app.click(COMPOSER).unwrap();
    key(&app, Key::UP);
    app.wait_until(EDITOR, focused);
    assert!(kept(&app.find(EDITOR).unwrap()));
}

#[test]
fn an_edit_is_sent_though_another_device_was_faster() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    send(&mut app, "the first words");
    key(&app, Key::UP);
    app.wait_until(EDITOR, focused);
    app.happens(&json!({
        "what": "edited", "chat": "dm-priya", "text": "the first words", "to": "other words",
    }));
    a_while(&mut app);
    assert_eq!(texts(&app.find(EDITOR).unwrap()), ["the first words"]);
    key(&app, Key::ENTER);
    app.wait_until(EDITOR, <[Node]>::is_empty);
    app.wait_until(WORDS, |all| {
        texts(all).last().unwrap().starts_with("the first words")
    });
}

#[test]
fn a_message_a_day_old_can_no_longer_be_edited_though_it_was_on_screen_all_the_time() {
    const BUTTONS: &str = ".sd-hover-bar .icon-button";
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["aging"]);
    open(&mut app, "Lucía Fenwick");
    let words = app.wait_until(WORDS, ends_with("nearly a day ago"));
    app.hover_on(words.last().unwrap()).unwrap();
    // React, reply, edit, and the menu.
    app.wait_until(BUTTONS, |all| all.len() == 4);
    key(&app, Key::F7);
    app.wait_until(BUTTONS, |all| all.len() == 3);
}
