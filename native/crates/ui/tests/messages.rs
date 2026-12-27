//! What can be done with a message of the demo account, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, item, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const WORDS: &str = ".sd-message-body .words";

/// The words of a message that has `part` in them.
fn message(app: &mut App<'_>, part: &str) -> Node {
    let has = |node: &Node| node.text.as_deref().is_some_and(|text| text.contains(part));
    let all = app.wait_until(WORDS, |all| all.iter().any(has));
    all.into_iter().find(has).unwrap()
}

/// Opens the menu of a message and takes one of its entries.
fn choose(app: &mut App<'_>, part: &str, entry: &str) {
    let on = message(app, part);
    app.click_on(&on, Button::Right).unwrap();
    let entry = item(app, entry);
    app.click_on(&entry, Button::Left).unwrap();
}

fn told(app: &mut App<'_>, what: &str) {
    app.wait_until(".toast .title", |toasts| texts(toasts).contains(&what));
}

/// A message of the user's own in the chat, and the last words in it.
fn own_last(app: &mut App<'_>) -> String {
    let last = app.wait_until(WORDS, |all| all.len() > 5).pop().unwrap();
    last.text.unwrap()
}

#[test]
fn a_message_has_a_menu() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let last = own_last(&mut app);
    let on = message(&mut app, &last);
    app.click_on(&on, Button::Right).unwrap();
    app.wait_until(".menu-item", |items| items.len() > 5);
    picture(&mut app, "message-menu.png");
    let copy = item(&mut app, "Copy text");
    app.click_on(&copy, Button::Left).unwrap();
    told(&mut app, "Copied message text");
}

#[test]
fn a_deletion_shows_the_message_and_asks() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let last = own_last(&mut app);
    choose(&mut app, &last, "Delete for me");
    let shown = app.wait_for(".modal .excerpt-text");
    assert_eq!(shown.text.as_deref(), Some(last.as_str()));
    picture(&mut app, "delete-message.png");
    // Turned away from, nothing happens.
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    message(&mut app, &last);
    // The button that does it has the focus.
    choose(&mut app, &last, "Delete for me");
    app.wait_until(".modal .button.danger", |b| b.iter().any(|b| b.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(WORDS, |all| !texts(all).contains(&last.as_str()));
    app.wait_until(".modal", <[Node]>::is_empty);
}

#[test]
fn a_message_says_when_it_was_sent_and_to_whom() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let last = own_last(&mut app);
    choose(&mut app, &last, "Message details");
    let labels = app.wait_until(".modal .fact-label", |labels| !labels.is_empty());
    assert_eq!(texts(&labels)[0], "Sent");
    assert_eq!(app.find(".modal .person-name").unwrap().len(), 1);
    picture(&mut app, "message-details.png");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
}

#[test]
fn a_pin_is_confirmed_and_seen_on_the_message() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let last = own_last(&mut app);
    choose(&mut app, &last, "Pin message");
    app.wait_for(".modal .excerpt");
    picture(&mut app, "pin-message.png");
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    told(&mut app, "Message pinned");
}
