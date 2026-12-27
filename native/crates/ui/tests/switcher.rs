//! The quick switcher in the demo, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{OPEN_ROW, demo, demo_with, nth, open, picture, row, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const FIELD: &str = ".palette-input";
const FOUND: &str = ".palette-item .title";
const CHOSEN: &str = ".palette-item.data-selected .title";
const HEADING: &str = ".palette-heading";
const SCOPE: &str = ".switcher-scope";
const NOTHING: &str = ".palette-nothing";
const MESSAGE: &str = ".message-row.data-current";

fn press(app: &App<'_>, key: Key) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

fn switcher(app: &mut App<'_>) {
    app.display.key('k', Modifiers::CTRL).unwrap();
    app.wait_until(FIELD, |fields| fields.iter().any(|field| field.focused));
}

fn gone(app: &mut App<'_>) {
    app.wait_until(".modal", <[Node]>::is_empty);
}

fn chosen(app: &mut App<'_>, title: &str) {
    app.wait_until(CHOSEN, |chosen| texts(chosen) == [title]);
}

fn says(app: &mut App<'_>, wanted: &str) {
    app.wait_until(FIELD, nth(0, |one| one.text.as_deref() == Some(wanted)));
}

#[test]
fn a_chat_in_a_space_is_found_and_opened_on_its_messages() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Annika Moreau");
    switcher(&mut app);
    app.wait_until(HEADING, |all| texts(all).contains(&"Unread"));
    picture(&mut app, "switcher.png");
    display.type_text("orchard").unwrap();
    chosen(&mut app, "Orchard · Release Train");
    app.wait_until(HEADING, |all| texts(all) == ["Best matches"]);
    picture(&mut app, "switcher-found.png");
    press(&app, Key::ENTER);
    gone(&mut app);
    app.wait_until(OPEN_ROW, |rows| texts(rows) == ["Orchard · Release Train"]);
    let newest = app.wait_until(MESSAGE, |rows| rows.iter().any(|row| row.focused));
    // It stays there.
    press(&app, Key::UP);
    app.wait_until(MESSAGE, |rows| {
        rows.iter().any(|row| row.focused && row.y < newest[0].y)
    });
}

#[test]
fn escape_goes_back_to_where_the_keyboard_was() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let chat = row(&mut app, "Annika Moreau");
    app.click_on(&chat, Button::Left).unwrap();
    app.wait_until(".chat-row", |rows| rows.iter().any(|row| row.focused));
    switcher(&mut app);
    display.type_text("qqqzzzxx").unwrap();
    app.wait_until(NOTHING, |all| texts(all) == ["Nothing matches “qqqzzzxx”."]);
    press(&app, Key::ESCAPE);
    gone(&mut app);
    app.wait_until(".chat-row", |rows| {
        let focused = rows.iter().find(|row| row.focused);
        focused.is_some_and(|row| (row.y - chat.y).abs() < row.height)
    });
}

#[test]
fn the_first_character_narrows_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Annika Moreau");
    switcher(&mut app);
    display.type_text("*").unwrap();
    app.wait_until(SCOPE, |scope| texts(scope) == ["Spaces"]);
    says(&mut app, "");
    app.wait_until(FOUND, |found| {
        texts(found) == ["Work", "Climbing Club", "Family"]
    });
    picture(&mut app, "switcher-spaces.png");
    // A space can be typed there too.
    display.type_text("climbing c").unwrap();
    says(&mut app, "climbing c");
    app.wait_until(FOUND, |found| texts(found) == ["Climbing Club"]);
    for _ in 0.."climbing c".len() {
        press(&app, Key::BACKSPACE);
    }
    says(&mut app, "");
    press(&app, Key::BACKSPACE);
    app.wait_until(SCOPE, <[Node]>::is_empty);
    // What is typed is kept by the buttons below.
    display.type_text("r").unwrap();
    says(&mut app, "r");
    let scopes = app.find(".switcher-prefix").unwrap();
    app.click_on(&scopes[1], Button::Left).unwrap();
    app.wait_until(SCOPE, |scope| texts(scope) == ["People"]);
    says(&mut app, "r");
    app.wait_until(FIELD, nth(0, |one| one.focused));
    // The arrows go round.
    app.wait_until(FOUND, |found| texts(found).first() == Some(&"Rafferty Obi"));
    let first = "Rafferty Obi";
    chosen(&mut app, first);
    press(&app, Key::UP);
    app.wait_until(CHOSEN, |now| {
        now.len() == 1 && texts(now) == ["Rosalind Hale"]
    });
    press(&app, Key::DOWN);
    chosen(&mut app, first);
}

#[test]
fn a_space_is_opened_on_its_tile() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    switcher(&mut app);
    display.type_text("*").unwrap();
    let found = app.wait_until(FOUND, |found| found.len() == 3);
    app.click_on(&found[1], Button::Left).unwrap();
    gone(&mut app);
    app.wait_until(".rail-item.data-selected .tile", |tiles| {
        tiles.iter().any(|tile| tile.focused)
    });
    app.wait_for(".space-button");
}

/// It opens a dialog of its own, and that gives the keyboard back to where it was at first.
#[test]
fn a_command_is_run() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    let chat = row(&mut app, "Annika Moreau");
    app.click_on(&chat, Button::Left).unwrap();
    app.wait_until(".chat-row", |rows| rows.iter().any(|row| row.focused));
    switcher(&mut app);
    display.type_text(">").unwrap();
    app.wait_until(SCOPE, |scope| texts(scope) == ["Commands"]);
    app.wait_until(FIELD, |fields| fields.iter().any(|field| field.focused));
    app.wait_until(HEADING, |all| texts(all).first() == Some(&"App"));
    picture(&mut app, "switcher-commands.png");
    display.type_text("create a space").unwrap();
    chosen(&mut app, "Create a space");
    press(&app, Key::ENTER);
    app.wait_until(".modal-header .title", |titles| {
        texts(titles) == ["Create a space"]
    });
    press(&app, Key::ESCAPE);
    gone(&mut app);
    app.wait_until(".chat-row", |rows| rows.iter().any(|row| row.focused));
}
