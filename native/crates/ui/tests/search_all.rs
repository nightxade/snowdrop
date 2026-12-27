//! The search over all chats in the demo, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{OPEN_ROW, demo, nth, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const FIELD: &str = ".palette-input";
const HEADING: &str = ".palette-heading";
const MESSAGE: &str = ".palette-message";
const EXCERPT: &str = ".palette-excerpt";
const NOTHING: &str = ".palette-nothing";

fn press(app: &App<'_>, key: Key) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

fn search(app: &mut App<'_>) {
    let keys = Modifiers::CTRL | Modifiers::SHIFT;
    app.display.key('F', keys).unwrap();
    app.wait_until(FIELD, |fields| fields.iter().any(|field| field.focused));
}

fn gone(app: &mut App<'_>) {
    app.wait_until(".modal", <[Node]>::is_empty);
}

fn is_chosen(node: &Node) -> bool {
    node.classes.iter().any(|class| class == "data-selected")
}

#[test]
fn a_message_is_found_and_gone_to() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Annika Moreau");
    search(&mut app);
    let begins = |text: &str| text.starts_with("Type to search every conversation.");
    app.wait_until(
        NOTHING,
        nth(0, |one| one.text.as_deref().is_some_and(begins)),
    );
    picture(&mut app, "search-all.png");
    display.type_text("copy").unwrap();
    let found = app.wait_until(EXCERPT, |all| !all.is_empty());
    assert!(texts(&found).iter().all(|text| text.contains("copy")));
    app.wait_until(MESSAGE, |all| all.first().is_some_and(is_chosen));
    picture(&mut app, "search-all-found.png");
    let wanted = found[0].text.clone().unwrap();
    press(&app, Key::ENTER);
    gone(&mut app);
    // The message has the keyboard, wherever it is.
    app.wait_until(".message-row.data-current", |rows| {
        rows.iter().any(|row| row.focused)
    });
    app.wait_until(".message-row .words", |all| {
        texts(all).contains(&wanted.as_str())
    });
    picture(&mut app, "search-all-gone-to.png");
}

#[test]
fn a_chat_is_found_by_name_before_messages() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    search(&mut app);
    display.type_text("orchard").unwrap();
    app.wait_until(HEADING, |all| texts(all).first() == Some(&"Groups"));
    let names = app.wait_until(".palette-item .title", |all| all.len() == 4);
    app.click_on(&names[1], Button::Left).unwrap();
    gone(&mut app);
    let title = names[1].text.clone().unwrap();
    app.wait_until(OPEN_ROW, |rows| texts(rows) == [title.as_str()]);
    app.wait_until(".message-row.data-current", |rows| {
        rows.iter().any(|row| row.focused)
    });
}

#[test]
fn nothing_found_is_said() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    // Its button does the same as the keys.
    app.click(".search-all").unwrap();
    app.wait_until(FIELD, |fields| fields.iter().any(|field| field.focused));
    display.type_text("qqqzzzxx").unwrap();
    app.wait_until(NOTHING, |all| texts(all) == ["No results for “qqqzzzxx”."]);
    picture(&mut app, "search-all-nothing.png");
    press(&app, Key::ESCAPE);
    gone(&mut app);
}
