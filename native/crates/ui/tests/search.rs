//! The search in a chat on the demo account, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const PANEL: &str = ".chat-search";
const FIELD: &str = ".chat-search .input";
const FOUND: &str = ".chat-search .found-message";
const COMPOSER: &str = ".sd-composer .composer-text";
const WORDS: &str = ".sd-message-body .words";

fn press(app: &App<'_>, key: Key) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

fn has_focus(app: &mut App<'_>, selector: &str) {
    app.wait_until(selector, |all| all.iter().any(|node| node.focused));
}

fn gone(app: &mut App<'_>) {
    app.wait_until(PANEL, <[Node]>::is_empty);
}

/// Opens the search with its keys, and types in it.
fn search(app: &mut App<'_>, text: &str) {
    app.display.key('f', Modifiers::CTRL).unwrap();
    has_focus(app, FIELD);
    app.display.type_text(text).unwrap();
}

/// Sends these to the chat that is open.
fn send(app: &mut App<'_>, all: &[&str]) {
    app.click(COMPOSER).unwrap();
    for text in all {
        app.display.type_text(text).unwrap();
        press(app, Key::ENTER);
        app.wait_until(WORDS, |words| {
            words.iter().any(|w| w.text.as_deref() == Some(text))
        });
    }
}

#[test]
fn a_message_is_found_and_gone_to() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Allotment Plot 14");
    send(&mut app, &["quince one", "quince two", "quince three"]);
    search(&mut app, "");
    picture(&mut app, "search-idle.png");
    // The members make room for it.
    assert!(app.find(".members").unwrap().is_empty());
    display.type_text("quince").unwrap();
    let found = app.wait_until(".chat-search .found-body .words", |all| all.len() == 3);
    assert_eq!(texts(&found), ["quince three", "quince two", "quince one"]);
    app.wait_until(".chat-search-count", |all| texts(all) == ["3 results"]);
    picture(&mut app, "search.png");

    // Down into them, along them, and up again.
    let is_on = |at: usize| move |all: &[Node]| all.len() == 3 && all[at].focused;
    press(&app, Key::DOWN);
    app.wait_until(FOUND, is_on(0));
    press(&app, Key::DOWN);
    app.wait_until(FOUND, is_on(1));
    press(&app, Key::UP);
    app.wait_until(FOUND, is_on(0));
    press(&app, Key::UP);
    has_focus(&mut app, FIELD);

    // Enter opens the newest. The search stays, and Escape ends it from the message.
    press(&app, Key::ENTER);
    has_focus(&mut app, ".message-row.data-current");
    app.wait_for(PANEL);
    press(&app, Key::ESCAPE);
    gone(&mut app);
    has_focus(&mut app, COMPOSER);
    app.wait_for(".members");
}

#[test]
fn it_ends_as_it_began_and_with_its_chat() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    // Escape does not clear it first.
    search(&mut app, "xyzzy");
    app.wait_until(".chat-search-none", |says| {
        texts(says) == ["No messages match “xyzzy”."]
    });
    picture(&mut app, "search-none.png");
    press(&app, Key::ESCAPE);
    gone(&mut app);
    has_focus(&mut app, COMPOSER);
    // What was typed is forgotten.
    search(&mut app, "");
    app.wait_until(FIELD, |field| texts(field) == [""]);
    // The same keys close it.
    display.key('f', Modifiers::CTRL).unwrap();
    gone(&mut app);
    has_focus(&mut app, COMPOSER);

    app.click(".sd-search-toggle").unwrap();
    has_focus(&mut app, FIELD);
    app.wait_for(".sd-search-toggle.data-active");
    open(&mut app, "Annika Moreau");
    gone(&mut app);
}

#[test]
fn escape_is_the_messages_own_once_the_user_went_elsewhere() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    send(&mut app, &["quince"]);
    search(&mut app, "quince");
    let found = app.wait_until(FOUND, |all| all.len() == 1);
    app.click_on(&found[0], Button::Left).unwrap();
    has_focus(&mut app, ".message-row.data-current");
    app.click(COMPOSER).unwrap();
    has_focus(&mut app, COMPOSER);
    let words = app.find(WORDS).unwrap();
    app.click_on(words.last().unwrap(), Button::Left).unwrap();
    has_focus(&mut app, ".message-row.data-current");
    press(&app, Key::ESCAPE);
    // The next key is answered after it.
    press(&app, Key::TAB);
    has_focus(&mut app, COMPOSER);
    app.wait_for(PANEL);
}

#[test]
fn what_is_found_follows_the_chat() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    send(&mut app, &["quince one", "quince two"]);
    search(&mut app, "quince");
    let found = app.wait_until(FOUND, |all| all.len() == 2);
    // Delete the newest with the keys that do not ask, from its message.
    app.click_on(&found[0], Button::Left).unwrap();
    has_focus(&mut app, ".message-row.data-current");
    app.display
        .key(Key::DELETE, Modifiers::CTRL | Modifiers::SHIFT)
        .unwrap();
    app.wait_until(FOUND, |all| all.len() == 1);
    app.wait_until(".chat-search-count", |all| texts(all) == ["1 result"]);
}
