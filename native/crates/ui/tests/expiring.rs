//! Messages that disappear, while the user is at them.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{
    COMPOSER, WORDS, demo, ends_with, focus_is_somewhere, has_focus, keeps_focus, open, texts,
};
use serde_json::json;
use snowdrop_journey::{App, Display, Key, Modifiers, Node};

const TEXT: &str = "gone soon";

/// Stands on a message that goes a few seconds after it was read.
fn on_a_message_that_goes(display: &Display) -> App<'_> {
    let mut app = demo(display);
    open(&mut app, "Priya Castellan");
    app.click(COMPOSER).unwrap();
    app.happens(&json!({
        "what": "message", "chat": "dm-priya", "text": TEXT, "goes_after_ms": 2500,
    }));
    app.wait_until(WORDS, ends_with(TEXT));
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    has_focus(&mut app, ".message-row.data-current");
    app
}

fn is_gone(app: &mut App<'_>) {
    app.wait_until(WORDS, |all| !texts(all).contains(&TEXT));
}

#[test]
fn its_menu_goes_with_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = on_a_message_that_goes(&display);
    display.key(Key::ENTER, Modifiers::CTRL).unwrap();
    app.wait_for(".menu-list");
    is_gone(&mut app);
    app.wait_until(".menu-list", <[Node]>::is_empty);
    keeps_focus(&mut app, ".message-row");
}

#[test]
fn the_reactions_to_choose_from_go_with_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = on_a_message_that_goes(&display);
    display.key('+', Modifiers::NONE).unwrap();
    app.wait_for(".emoji-picker");
    is_gone(&mut app);
    app.wait_until(".emoji-picker", <[Node]>::is_empty);
    focus_is_somewhere(&mut app);
}
