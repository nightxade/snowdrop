//! Picking an emoji to react with, in the demo, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, item, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const ROW: &str = ".message-row.data-current";
const QUICK: &str = ".quick-reaction";
const ACTIVE: &str = ".emoji-choice.data-active";
const LABEL: &str = ".emoji-preview-label";
const SEARCH: &str = ".emoji-search";

/// Opens a chat with the focus on its newest message.
fn at_newest(app: &mut App<'_>) {
    open(app, "Lucía Fenwick");
    let words = app.wait_until(".sd-message-body .words", |all| all.len() > 5);
    app.click_on(words.last().unwrap(), Button::Left).unwrap();
    app.wait_until(ROW, |rows| rows.iter().any(|row| row.focused));
}

fn press(app: &mut App<'_>, key: Key) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

/// Opens the picker with the button of the bar.
fn open_picker(app: &mut App<'_>) {
    let quick = app.wait_until(QUICK, |quick| quick.len() == 3);
    let bar = app.wait_for(".sd-hover-bar");
    // The button after the three.
    let last = &quick[2];
    let beside = last.x + last.width * 1.5;
    assert!(beside < bar.x + bar.width);
    let buttons = app.find(".sd-hover-bar .icon-button").unwrap();
    let add = buttons
        .iter()
        .find(|b| b.x <= beside && beside < b.x + b.width);
    app.click_on(add.unwrap(), Button::Left).unwrap();
    app.wait_until(SEARCH, |search| search.iter().any(|s| s.focused));
}

fn is_in_hand(app: &mut App<'_>, label: &str) {
    app.wait_until(LABEL, |shown| texts(shown) == [label]);
}

fn closed(app: &mut App<'_>) {
    app.wait_until(SEARCH, <[Node]>::is_empty);
}

/// The row of the message has the focus again.
fn back_on_message(app: &mut App<'_>) {
    app.wait_until(ROW, |rows| rows.iter().any(|row| row.focused));
}

/// Opens the menu of the newest message at its reactions, which begin with those that were used.
fn reactions(app: &mut App<'_>) -> Vec<String> {
    app.display.key(Key::F10, Modifiers::SHIFT).unwrap();
    let more = item(app, "Add reaction");
    app.click_on(&more, Button::Left).unwrap();
    let all = app.wait_until(".menu-item .text", |all| {
        texts(all).contains(&"More reactions…")
    });
    let all = texts(&all);
    let end = all.iter().position(|text| *text == "More reactions…");
    let own = &all[end.unwrap() - 3..end.unwrap()];
    own.iter().map(|text| (*text).to_owned()).collect()
}

#[test]
fn an_emoji_is_found_and_picked_with_the_keyboard() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    at_newest(&mut app);
    press(&mut app, Key::from('+'));
    app.wait_until(SEARCH, |search| search.iter().any(|s| s.focused));
    app.wait_for(".emoji-preview-hint");
    // At 100% everything is drawn at nine tenths.
    let padding = 20.0;
    let width = app.wait_for(".emoji-preview").width + padding;
    assert!((width - 352.0 * 0.9).abs() <= 1.0, "{width}");
    picture(&mut app, "emoji.png");
    display.type_text("orange h").unwrap();
    is_in_hand(&mut app, "Orange heart");
    picture(&mut app, "emoji-search.png");
    press(&mut app, Key::ENTER);
    closed(&mut app);
    back_on_message(&mut app);
    assert_eq!(reactions(&mut app)[0], "🧡");
}

#[test]
fn the_picker_opens_from_the_bar_and_from_the_menu() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    at_newest(&mut app);
    open_picker(&mut app);
    // The one the pointer is on is the one in hand.
    let all = app.wait_until(".emoji-choice", |all| all.len() > 40);
    app.hover_on(&all[1]).unwrap();
    is_in_hand(&mut app, "Grinning face with big eyes");
    app.click_on(&all[1], Button::Left).unwrap();
    closed(&mut app);
    back_on_message(&mut app);
    assert_eq!(reactions(&mut app)[0], "😃");
    let more = item(&mut app, "More reactions…");
    app.click_on(&more, Button::Left).unwrap();
    app.wait_until(SEARCH, |search| search.iter().any(|s| s.focused));
    // Its bar is there for as long as it is.
    display.move_pointer(5, 5).unwrap();
    app.wait_for(".sd-hover-bar");
    press(&mut app, Key::ESCAPE);
    closed(&mut app);
    back_on_message(&mut app);
    app.wait_until(".sd-hover-bar", <[Node]>::is_empty);
}

#[test]
fn the_arrows_go_through_the_emoji() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    at_newest(&mut app);
    press(&mut app, Key::from('+'));
    app.wait_until(SEARCH, |search| search.iter().any(|s| s.focused));
    display.move_pointer(5, 5).unwrap();
    press(&mut app, Key::DOWN);
    is_in_hand(&mut app, "Grinning face");
    press(&mut app, Key::RIGHT);
    is_in_hand(&mut app, "Grinning face with big eyes");
    // Down past what is in view, and up again: never outside it, nor under the heading.
    let preview = app.wait_for(".emoji-preview");
    let inside = |app: &mut App<'_>, when: &str| {
        let headings = app.find(".emoji-heading").unwrap();
        let top = headings.iter().map(|h| h.y).fold(f64::MAX, f64::min);
        let height = headings[0].height;
        let active = app.wait_until(ACTIVE, |active| {
            active.len() == 1
                && active[0].y >= top + height - 1.0
                && active[0].y + active[0].height <= preview.y + 1.0
        });
        assert_eq!(active.len(), 1, "{when}");
    };
    for _ in 0..30 {
        press(&mut app, Key::DOWN);
    }
    inside(&mut app, "30 rows down");
    picture(&mut app, "emoji-down.png");
    for _ in 0..12 {
        press(&mut app, Key::UP);
    }
    inside(&mut app, "12 rows up");
    // Nothing is found, and then something is.
    display.type_text("qqq").unwrap();
    let nothing = app.wait_for(".emoji-nothing");
    assert_eq!(nothing.text.as_deref(), Some("No emoji match “qqq”"));
    picture(&mut app, "emoji-nothing.png");
}

#[test]
fn a_hand_takes_the_tone_that_is_chosen() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    at_newest(&mut app);
    press(&mut app, Key::from('+'));
    app.wait_until(SEARCH, |search| search.iter().any(|s| s.focused));
    display.type_text("waving hand").unwrap();
    is_in_hand(&mut app, "Waving hand");
    for _ in 0..5 {
        app.click(".emoji-tone").unwrap();
    }
    picture(&mut app, "emoji-tone.png");
    app.click(SEARCH).unwrap();
    press(&mut app, Key::DOWN);
    is_in_hand(&mut app, "Waving hand");
    press(&mut app, Key::ENTER);
    closed(&mut app);
    back_on_message(&mut app);
    assert_eq!(reactions(&mut app)[0], "👋🏿");
}
