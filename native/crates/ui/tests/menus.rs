//! Menus and what comes after them, on the demo account, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{OPEN_ROW, ROW, demo, picture, row, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const ITEM: &str = ".menu-item";
const TITLE: &str = ".sd-conversation-row .title";

/// The entry with this label.
fn item(app: &mut App<'_>, label: &str) -> Node {
    let labels = app.wait_until(".menu-item .text", |texts| {
        texts.iter().any(|text| text.text.as_deref() == Some(label))
    });
    let at = labels
        .iter()
        .position(|text| text.text.as_deref() == Some(label));
    app.find(ITEM).unwrap().swap_remove(at.unwrap())
}

fn wait_for_focus(app: &mut App<'_>, label: &str) {
    app.wait_until(".menu-item", |items| items.iter().any(|item| item.focused));
    let started = Instant::now();
    while !item(app, label).focused {
        assert!(started.elapsed().as_secs() < 5, "{label} has no focus");
        sleep(Duration::from_millis(10));
    }
}

fn gone(app: &mut App<'_>) {
    app.wait_until(".menu-list", <[Node]>::is_empty);
}

#[test]
fn a_right_click_opens_the_menu_of_a_chat() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let before = app.find(".sd-conversation-row.data-muted").unwrap().len();
    let oren = row(&mut app, "Oren Blackwood");
    app.click_on(&oren, Button::Right).unwrap();
    let mute = item(&mut app, "Mute");
    app.hover_on(&mute).unwrap();
    // The submenu opens beside the entry.
    let hour = item(&mut app, "For 1 hour");
    assert!(hour.x >= mute.x + mute.width, "{hour:?}, {mute:?}");
    picture(&mut app, "menu.png");
    app.click_on(&hour, Button::Left).unwrap();
    gone(&mut app);
    let muted = ".sd-conversation-row.data-muted";
    app.wait_until(muted, |rows| rows.len() == before + 1);
    // Its menu offers the way back now.
    app.click_on(&oren, Button::Right).unwrap();
    let unmute = item(&mut app, "Unmute");
    app.click_on(&unmute, Button::Left).unwrap();
    app.wait_until(muted, |rows| rows.len() == before);
}

#[test]
fn a_click_elsewhere_closes_a_menu() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let oren = row(&mut app, "Oren Blackwood");
    app.click_on(&oren, Button::Right).unwrap();
    item(&mut app, "Copy ID");
    app.click(".sd-chat").unwrap();
    gone(&mut app);
}

#[test]
fn a_menu_is_walked_with_the_keys() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    app.click(".sd-conversation-row.data-pinned").unwrap();
    app.wait_until(".chat-row", |rows| rows[0].focused);
    display.key(Key::F10, Modifiers::SHIFT).unwrap();
    wait_for_focus(&mut app, "Mark as unread");
    // A letter goes to the next entry that starts with it.
    display.key('m', Modifiers::NONE).unwrap();
    wait_for_focus(&mut app, "Mute");
    display.key(Key::RIGHT, Modifiers::NONE).unwrap();
    wait_for_focus(&mut app, "For 15 minutes");
    display.key(Key::END, Modifiers::NONE).unwrap();
    wait_for_focus(&mut app, "Until I turn it back on");
    display.key(Key::LEFT, Modifiers::NONE).unwrap();
    wait_for_focus(&mut app, "Mute");
    assert!(app.find(ITEM).unwrap().iter().all(|item| item.x < 400.0));
    display.key(Key::DOWN, Modifiers::NONE).unwrap();
    wait_for_focus(&mut app, "Unpin");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    gone(&mut app);
    app.wait_until(".chat-row", |rows| rows[0].focused);
    // Ctrl+Enter opens it too, and Enter chooses.
    display.key(Key::ENTER, Modifiers::CTRL).unwrap();
    display.key('u', Modifiers::NONE).unwrap();
    wait_for_focus(&mut app, "Unpin");
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".sd-conversation-row.data-pinned", <[Node]>::is_empty);
    // The chat is somewhere else in the list, still with the keyboard on it.
    let rows = app.wait_until(".chat-row", |rows| rows.iter().any(|row| row.focused));
    assert!(!rows[0].focused);
}

#[test]
fn a_shortcut_closes_the_menu_first() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let oren = row(&mut app, "Oren Blackwood");
    app.click_on(&oren, Button::Right).unwrap();
    item(&mut app, "Copy ID");
    display.key(Key::DOWN, Modifiers::ALT).unwrap();
    app.wait_until(OPEN_ROW, |open| open.len() == 1);
    gone(&mut app);
}

#[test]
fn one_undo_brings_back_all_that_was_archived() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let before = app.find(TITLE).unwrap();
    for left in [before.len() - 1, before.len() - 2] {
        let first = app.find(ROW).unwrap().swap_remove(0);
        app.hover_on(&first).unwrap();
        let archive = app
            .find(".sd-conversation-row .row-actions .icon-button")
            .unwrap();
        app.click_on(&archive[1], Button::Left).unwrap();
        app.wait_until(ROW, |rows| rows.len() == left);
    }
    app.wait_until(".toast .title", |said| {
        said.len() == 1 && texts(said)[0].starts_with("2 chats archived.")
    });
    picture(&mut app, "toast.png");
    app.click(".toast .action").unwrap();
    app.wait_until(TITLE, |titles| texts(titles) == texts(&before));
    app.wait_until(".toast", <[Node]>::is_empty);
}

#[test]
fn a_toast_goes_by_itself_but_not_while_the_user_is_on_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let oren = row(&mut app, "Oren Blackwood");
    app.click_on(&oren, Button::Left).unwrap();
    let focused = |rows: &[Node]| rows.iter().any(|row| row.focused);
    app.wait_until(".chat-row", focused);
    display.key(Key::F10, Modifiers::SHIFT).unwrap();
    let unread = item(&mut app, "Mark as unread");
    app.click_on(&unread, Button::Left).unwrap();
    app.wait_for(".toast");
    let started = Instant::now();
    display.key('t', Modifiers::ALT).unwrap();
    app.wait_until(".toast", |toasts| toasts[0].focused);
    sleep(Duration::from_millis(1500));
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".chat-row", focused);
    sleep(Duration::from_millis(4900).saturating_sub(started.elapsed()));
    app.wait_for(".toast");
    app.wait_until(".toast", <[Node]>::is_empty);
}

#[test]
fn a_space_and_its_categories_have_menus() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let tile = app.find(".rail-item.hue .tile").unwrap().swap_remove(0);
    app.click_on(&tile, Button::Left).unwrap();
    app.click(".space-button").unwrap();
    let read = item(&mut app, "Mark all as read");
    assert!(read.enabled);
    app.click_on(&read, Button::Left).unwrap();
    gone(&mut app);
    app.wait_until(ROW, |rows| {
        let unread = |row: &Node| row.classes.contains(&"data-unread".into());
        !rows.iter().any(unread)
    });
    // The tile has the same menu, with nothing left to read.
    app.click_on(&tile, Button::Right).unwrap();
    assert!(!item(&mut app, "Mark all as read").enabled);
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    gone(&mut app);

    let titles = app.find(".section-toggle .title").unwrap();
    let toggle = app.find(".section-toggle").unwrap().swap_remove(0);
    app.hover_on(&toggle).unwrap();
    let more = app.find(".section-more").unwrap().swap_remove(0);
    app.click_on(&more, Button::Left).unwrap();
    let down = item(&mut app, "Move down");
    app.click_on(&down, Button::Left).unwrap();
    app.wait_until(".section-toggle .title", |now| {
        now[0].text == titles[1].text
    });
}
