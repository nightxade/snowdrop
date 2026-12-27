//! Where the keyboard is after a shortcut opened another chat or space.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{OPEN_ROW, demo_with, first_space, open, picture, row, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const COMPOSER: &str = ".sd-composer .composer-text";
const MESSAGE: &str = ".message-row.data-current";
const ROW: &str = ".chat-row";
const TILE: &str = ".sd-rail .";

fn alt(app: &App<'_>, key: impl Into<Key>) {
    app.display.key(key, Modifiers::ALT).unwrap();
}

fn is_open(app: &mut App<'_>, title: &str) {
    app.wait_until(OPEN_ROW, |open| texts(open) == [title]);
}

fn has_focus(app: &mut App<'_>, selector: &str) -> Node {
    let all = app.wait_until(selector, |all| all.iter().any(|node| node.focused));
    all.into_iter().find(|node| node.focused).unwrap()
}

/// The open chat's row in the sidebar has the focus.
fn open_row_has_focus(app: &mut App<'_>) {
    app.wait_until(".", |all| {
        let has = |node: &Node, class: &str| node.classes.iter().any(|c| c == class);
        let open = all
            .iter()
            .find(|node| has(node, "sd-conversation-row") && has(node, "data-selected"));
        let focused = all
            .iter()
            .find(|node| has(node, "chat-row") && node.focused);
        let (Some(open), Some(focused)) = (open, focused) else {
            return false;
        };
        (open.y - focused.y).abs() < focused.height / 2.0
    });
}

#[test]
fn from_a_row_of_the_sidebar_it_goes_to_the_next_row() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    let first = row(&mut app, "Annika Moreau");
    app.click_on(&first, Button::Left).unwrap();
    is_open(&mut app, "Annika Moreau");
    open_row_has_focus(&mut app);
    for title in ["Rafferty Obi", "Marlowe Quist", "Priya Castellan"] {
        alt(&app, Key::DOWN);
        is_open(&mut app, title);
        open_row_has_focus(&mut app);
    }
    picture(&mut app, "focus-row.png");
    display
        .key(Key::DOWN, Modifiers::ALT | Modifiers::SHIFT)
        .unwrap();
    is_open(&mut app, "Thursday Wheel Club");
    open_row_has_focus(&mut app);
}

#[test]
fn from_a_chat_it_goes_to_the_messages_of_the_next() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    open(&mut app, "Annika Moreau");
    app.click(COMPOSER).unwrap();
    has_focus(&mut app, COMPOSER);
    alt(&app, Key::DOWN);
    is_open(&mut app, "Rafferty Obi");
    let newest = has_focus(&mut app, MESSAGE);
    let rows = app.find(".message-row").unwrap();
    assert!((rows.last().unwrap().y - newest.y).abs() < 1.0);
    // From there the arrows go on.
    display.key(Key::UP, Modifiers::NONE).unwrap();
    app.wait_until(MESSAGE, |rows| {
        rows.iter().any(|row| row.focused && row.y < newest.y)
    });
    display
        .key(Key::DOWN, Modifiers::ALT | Modifiers::SHIFT)
        .unwrap();
    is_open(&mut app, "Marlowe Quist");
    has_focus(&mut app, MESSAGE);
}

/// Its messages are there before the first of them is drawn.
#[test]
fn back_in_a_chat_it_is_on_the_messages_too() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    open(&mut app, "Annika Moreau");
    app.click(COMPOSER).unwrap();
    has_focus(&mut app, COMPOSER);
    alt(&app, Key::DOWN);
    is_open(&mut app, "Rafferty Obi");
    has_focus(&mut app, MESSAGE);
    alt(&app, Key::UP);
    is_open(&mut app, "Annika Moreau");
    has_focus(&mut app, MESSAGE);
}

#[test]
fn in_the_sidebar_it_goes_to_the_open_chat_of_the_next_space() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    let first = row(&mut app, "Annika Moreau");
    app.click_on(&first, Button::Left).unwrap();
    open_row_has_focus(&mut app);
    alt(&app, 'n');
    app.wait_until(".sd-conversation-row .title", |all| {
        !all.is_empty() && !texts(all).contains(&"Annika Moreau")
    });
    has_focus(&mut app, ROW);
    alt(&app, 'p');
    is_open(&mut app, "Annika Moreau");
    open_row_has_focus(&mut app);
}

#[test]
fn on_the_rail_it_goes_to_the_tile_of_the_next_space() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    first_space(&mut app);
    let tile = has_focus(&mut app, TILE);
    alt(&app, 'n');
    app.wait_until(TILE, |all| {
        all.iter()
            .any(|node| node.focused && node.y > tile.y + 20.0)
    });
    alt(&app, 'p');
    app.wait_until(TILE, |all| {
        all.iter()
            .any(|node| node.focused && (node.y - tile.y).abs() < 1.0)
    });
}

#[test]
fn what_went_with_the_chat_leaves_it_to_the_list() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    open(&mut app, "Annika Moreau");
    let newest = app.wait_until(".message-row", |rows| rows.len() > 3).pop();
    app.click_on(&newest.unwrap(), Button::Left).unwrap();
    has_focus(&mut app, MESSAGE);
    alt(&app, 'n');
    has_focus(&mut app, ROW);
}

/// The space changes with the chat, but it was the chat the user asked for.
#[test]
fn it_goes_to_the_messages_of_a_chat_in_another_space() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    open(&mut app, "Annika Moreau");
    app.click(COMPOSER).unwrap();
    has_focus(&mut app, COMPOSER);
    // The one before the first is the last, in another space.
    let back = Modifiers::ALT | Modifiers::SHIFT;
    let mut steps = 0;
    while app.find(".space-button").unwrap().is_empty() {
        let before = texts(&app.find(OPEN_ROW).unwrap()).join(" ");
        display.key(Key::UP, back).unwrap();
        app.wait_until(OPEN_ROW, |open| {
            !open.is_empty() && texts(open).join(" ") != before
        });
        steps += 1;
        assert!(steps < 20, "it stays in Home");
    }
    let newest = has_focus(&mut app, MESSAGE);
    display.key(Key::UP, Modifiers::NONE).unwrap();
    app.wait_until(MESSAGE, |rows| {
        rows.iter().any(|row| row.focused && row.y < newest.y)
    });
}
