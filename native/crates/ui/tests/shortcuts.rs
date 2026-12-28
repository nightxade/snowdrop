//! The sheet of shortcuts in the demo.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, demo_with, nth, picture, texts};
use snowdrop_journey::{Display, Key, Modifiers, Node};

const HEADING: &str = ".shortcut-heading";

#[test]
fn it_opens_by_its_keys_and_is_scrolled_with_the_keyboard() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    display.key('/', Modifiers::CTRL).unwrap();
    app.wait_until(".shortcut-groups", |all| all.iter().any(|all| all.focused));
    let before = app.find(HEADING).unwrap();
    assert!(texts(&before).ends_with(&["Lists"]));
    picture(&mut app, "shortcuts.png");
    display.key(Key::DOWN, Modifiers::NONE).unwrap();
    app.wait_until(HEADING, nth(0, |one| one.y < before[0].y));
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
}

/// Nothing has the keyboard before the user goes somewhere, so Vim's keys are for the app.
#[test]
fn vims_keys_are_in_it_and_work_from_the_start() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    let all = app.find(".").unwrap();
    assert!(!all.iter().any(|node| node.focused));
    display.type_text("?").unwrap();
    app.wait_until(".shortcut-or", |all| !all.is_empty());
    picture(&mut app, "shortcuts-vim.png");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    // What was closed leaves the keyboard among the chats.
    common::keeps_focus(&mut app, ".sd-sidebar .chat-row");
}

#[test]
fn tab_begins_at_the_beginning() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = common::demo(&display);
    // Which is the way out of the demo.
    display.key(Key::TAB, Modifiers::NONE).unwrap();
    app.wait_until(".sd-demo-banner .button", nth(0, |button| button.focused));
}
