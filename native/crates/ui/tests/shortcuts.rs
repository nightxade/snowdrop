//! The sheet of shortcuts in the demo.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, demo_with, nth, picture, texts};
use snowdrop_journey::{Colour, Display, Key, Modifiers, Node};

const HEADING: &str = ".shortcut-heading";
const DIALOG: Colour = Colour(0x21, 0x25, 0x2c);
const ACCENT: Colour = Colour(0x5f, 0xbf, 0x9f);

#[test]
fn it_opens_by_its_keys_and_is_scrolled_with_the_keyboard() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    display.key('/', Modifiers::CTRL).unwrap();
    app.wait_until(".shortcut-groups", |all| all.iter().any(|all| all.focused));
    let before = app.find(HEADING).unwrap();
    assert!(texts(&before).ends_with(&["Lists"]));
    picture(&mut app, "shortcuts.png");
    // Nobody went to the list, so it has no ring yet.
    let title = app.wait_for(".modal .title");
    app.hover_on(&title).unwrap();
    let list = app.wait_for(".shortcut-groups");
    let edge = (list.x - 2.5, before[1].y);
    // At once: GTK takes a ring away after a few seconds.
    assert_eq!(app.colour(edge).unwrap(), DIALOG);
    let cap = &app.find(".key").unwrap()[1];
    // With its padding the cap of one letter is a square.
    let width = cap.width + 2.0 * 6.0 * 0.9;
    assert!((width - cap.height).abs() < 1.0, "{cap:?}");
    let has_focus = |all: &[Node]| all.iter().any(|all| all.focused);
    display.key(Key::TAB, Modifiers::NONE).unwrap();
    app.wait_until(".shortcut-groups", |all| !has_focus(all));
    display.key(Key::TAB, Modifiers::SHIFT).unwrap();
    app.wait_until(".shortcut-groups", has_focus);
    app.wait_for_colour(edge, ACCENT);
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
