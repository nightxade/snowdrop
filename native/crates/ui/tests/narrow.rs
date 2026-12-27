//! Windows with no room for everything beside the chat: the panels open over it.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{OPEN_ROW, ROW, demo, demo_with, open, picture, row, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const NAVIGATION: &str = ".sd-navigation-toggle";
/// Opening a chat goes there, unless the settings say otherwise.
const MESSAGE: &str = ".message-row";
const FIELD: &str = ".composer-text";
const DRAWER: &str = ".sheet-layer .sd-rail";

fn waits_for_focus(app: &mut App<'_>, on: &str) {
    app.wait_until(on, |found| found.iter().any(|node| node.focused));
}

fn press(display: &Display, key: impl Into<Key>, held: Modifiers) {
    display.key(key, held).unwrap();
}

/// The drawer is where it stays: what is in it can be clicked.
fn slid_in(app: &mut App<'_>) {
    app.wait_until(DRAWER, |rail| rail.iter().any(|rail| rail.x >= 0.0));
}

#[test]
fn the_chats_are_over_the_chat_until_one_is_picked() {
    let display = Display::start(560, 700).unwrap();
    let mut app = demo(&display);
    // With no chat open they are there from the start.
    slid_in(&mut app);
    picture(&mut app, "narrow-chats.png");
    let row = row(&mut app, "Annika Moreau");
    app.click_on(&row, Button::Left).unwrap();
    app.wait_until(DRAWER, <[Node]>::is_empty);
    waits_for_focus(&mut app, MESSAGE);
    picture(&mut app, "narrow-chat.png");

    // Escape brings the keyboard back to the button.
    app.click(NAVIGATION).unwrap();
    app.wait_for(DRAWER);
    press(&display, Key::ESCAPE, Modifiers::NONE);
    app.wait_until(DRAWER, <[Node]>::is_empty);
    waits_for_focus(&mut app, NAVIGATION);

    // Picking the one that is open closes them, too.
    app.click(NAVIGATION).unwrap();
    slid_in(&mut app);
    let open = app.wait_until(OPEN_ROW, |rows| rows.len() == 1);
    app.click_on(&open[0], Button::Left).unwrap();
    app.wait_until(DRAWER, <[Node]>::is_empty);
    waits_for_focus(&mut app, MESSAGE);
}

#[test]
fn members_and_search_open_over_the_chat() {
    let display = Display::start(900, 700).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Book Nook");
    // They were not asked for here.
    assert!(app.find(".sd-members").unwrap().is_empty());
    app.click(".sd-member-toggle").unwrap();
    app.wait_for(".sheet-layer .sd-members");
    app.wait_for(".members-title");
    picture(&mut app, "narrow-members.png");
    press(&display, Key::ESCAPE, Modifiers::NONE);
    app.wait_until(".sd-members", <[Node]>::is_empty);
    waits_for_focus(&mut app, ".sd-member-toggle");

    press(&display, 'f', Modifiers::CTRL);
    app.wait_for(".sheet-layer .sd-search-panel");
    display.type_text("the").unwrap();
    app.wait_until(".chat-search .found-message", |found| !found.is_empty());
    picture(&mut app, "narrow-search.png");
    // The newest one: the search goes, and the message has the keyboard.
    press(&display, Key::ENTER, Modifiers::NONE);
    app.wait_until(".sd-search-panel", <[Node]>::is_empty);
    waits_for_focus(&mut app, MESSAGE);
    // It goes on where it was.
    press(&display, 'f', Modifiers::CTRL);
    app.wait_until(".chat-search .found-message", |found| !found.is_empty());
    press(&display, Key::ESCAPE, Modifiers::NONE);
    app.wait_until(".sd-search-panel", <[Node]>::is_empty);
    waits_for_focus(&mut app, FIELD);
    press(&display, 'f', Modifiers::CTRL);
    app.wait_for(".sd-search-panel");
    assert!(app.find(".chat-search .found-message").unwrap().is_empty());
}

#[test]
fn the_window_can_change_its_width_while_in_use() {
    let display = Display::start(1200, 700).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Book Nook");
    app.wait_for(".sd-members");
    app.click(FIELD).unwrap();
    waits_for_focus(&mut app, FIELD);
    display.resize(900, 700).unwrap();
    app.wait_until(".sd-members", <[Node]>::is_empty);
    display.resize(680, 700).unwrap();
    app.wait_for(NAVIGATION);
    app.wait_until(ROW, <[Node]>::is_empty);
    display.type_text("still here").unwrap();
    app.wait_until(FIELD, |field| texts(field) == ["still here"]);
    // The display cannot make it wider again, but what is smaller has more room.
    for _ in 0..5 {
        press(&display, '-', Modifiers::CTRL);
    }
    app.wait_until(ROW, |rows| !rows.is_empty());
    app.wait_for(".sd-members");
    app.wait_until(NAVIGATION, <[Node]>::is_empty);
    assert!(app.find(FIELD).unwrap()[0].focused);
}

#[test]
fn a_click_beside_the_gallery_closes_it() {
    let display = Display::start(900, 700).unwrap();
    let mut app = demo_with(&display, &["files"]);
    open(&mut app, "Lucía Fenwick");
    app.click(".sd-gallery-toggle").unwrap();
    app.wait_until(".sheet-layer .gallery", |panel| {
        // All of it is there: the frame of the window counts, too.
        panel.iter().any(|panel| panel.x < 591.0)
    });
    picture(&mut app, "narrow-gallery.png");
    // A click right after it came was not meant for what is beside it.
    std::thread::sleep(std::time::Duration::from_millis(500));
    display.click(300, 400, Button::Left).unwrap();
    app.wait_until(".sheet-layer .gallery", <[Node]>::is_empty);
    waits_for_focus(&mut app, ".sd-gallery-toggle");
}
