//! Forwarding on the demo account, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, demo_with, item, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const WORDS: &str = ".sd-message-body .words";
const SEARCH: &str = ".palette-input";
const ITEM: &str = ".palette-item";
const PICKED: &str = ".palette-item.data-checked .title";
const ON: &str = ".palette-item.data-selected .title";
const NAMES: &str = ".forward-names";
const MAIN: &str = ".modal-footer .button.primary";
const TEXT: &str = ".area-text";
const LEFT_OUT: &str = ".forwarded-file .icon-button";

fn press(display: &Display, key: Key) {
    display.key(key, Modifiers::NONE).unwrap();
}

/// Opens the dialog for the newest message with words.
fn forward_newest(app: &mut App<'_>) -> String {
    let last = app.wait_until(WORDS, |all| all.len() > 5).pop().unwrap();
    app.click_on(&last, Button::Right).unwrap();
    let entry = item(app, "Forward");
    app.click_on(&entry, Button::Left).unwrap();
    app.wait_until(SEARCH, focused);
    last.text.unwrap()
}

fn focused(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| node.focused)
}

fn says(app: &mut App<'_>, selector: &str, what: &[&str]) {
    app.wait_until(selector, |nodes| texts(nodes) == what);
}

fn closed(app: &mut App<'_>) {
    app.wait_until(".modal", <[Node]>::is_empty);
}

#[test]
fn a_message_is_looked_over_and_forwarded_by_keyboard() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let words = forward_newest(&mut app);
    says(&mut app, ".forwarded-text", &[&words]);
    picture(&mut app, "forward.png");
    assert!(!app.find(MAIN).unwrap()[0].enabled);
    display.type_text("ines").unwrap();
    says(&mut app, ON, &["Ines Okafor"]);
    press(&display, Key::ENTER);
    says(&mut app, PICKED, &["Ines Okafor"]);
    says(&mut app, NAMES, &["Ines Okafor"]);
    picture(&mut app, "forward-search.png");
    // The field still has the keyboard: what is typed searches on.
    display.key('a', Modifiers::CTRL).unwrap();
    display.type_text("book").unwrap();
    says(&mut app, ON, &["Book Nook"]);
    press(&display, Key::ENTER);
    says(&mut app, NAMES, &["Ines Okafor and Book Nook"]);
    display.key(Key::ENTER, Modifiers::CTRL).unwrap();
    app.wait_until(TEXT, focused);
    // As high as an empty one, with so little in it.
    app.wait_until(".area", |area| area.len() == 1 && area[0].height < 112.0);
    picture(&mut app, "forward-edit.png");
    display.type_text(" and more").unwrap();
    display.key(Key::ENTER, Modifiers::CTRL).unwrap();
    closed(&mut app);
    app.wait_until(".toast .title", |toasts| {
        texts(toasts).contains(&"Forwarded to 2 chats")
    });
    open(&mut app, "Ines Okafor");
    let sent = format!("{words} and more");
    app.wait_until(WORDS, |all| {
        texts(all)
            .last()
            .is_some_and(|last| last.starts_with(&sent))
    });
}

#[test]
fn the_list_is_walked_and_clicked() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    forward_newest(&mut app);
    let titles = app.wait_until(".palette-item .title", |all| all.len() > 3);
    let title = |at: usize| titles[at].text.clone().unwrap();
    says(&mut app, ON, &[&title(0)]);
    press(&display, Key::DOWN);
    press(&display, Key::DOWN);
    press(&display, Key::UP);
    says(&mut app, ON, &[&title(1)]);
    press(&display, Key::ENTER);
    says(&mut app, PICKED, &[&title(1)]);
    // The pointer takes a chat too, and the keyboard goes on from there.
    let third = app.find(ITEM).unwrap().swap_remove(2);
    app.click_on(&third, Button::Left).unwrap();
    says(&mut app, PICKED, &[&title(1), &title(2)]);
    assert!(focused(&app.find(SEARCH).unwrap()));
    press(&display, Key::ENTER);
    says(&mut app, PICKED, &[&title(1)]);
    // All the way to the end, past what was in sight. The pointer lies still meanwhile.
    press(&display, Key::END);
    says(&mut app, ON, &["Wren Galloway"]);
    picture(&mut app, "forward-end.png");
    press(&display, Key::HOME);
    says(&mut app, ON, &[&title(0)]);
    app.wait_until(".palette-heading", |all| {
        texts(all).contains(&"Recent chats")
    });
    press(&display, Key::ESCAPE);
    closed(&mut app);
}

#[test]
fn a_file_can_be_left_out_and_the_keyboard_stays() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["files"]);
    open(&mut app, "Lucía Fenwick");
    let card = app.wait_until(".file-card", |cards| cards.len() == 2);
    app.click_on(&card[0], Button::Right).unwrap();
    let entry = item(&mut app, "Forward");
    app.click_on(&entry, Button::Left).unwrap();
    app.wait_until(".forwarded-says", |all| {
        !all.is_empty()
            && !all
                .iter()
                .any(|one| one.text.as_deref() == Some("Downloading…"))
    });
    picture(&mut app, "forward-photo.png");
    display.type_text("bram").unwrap();
    press(&display, Key::ENTER);
    let files = app.find(LEFT_OUT).unwrap().len();
    app.click(MAIN).unwrap();
    app.wait_until(TEXT, focused);
    display.type_text("look").unwrap();
    let remove = app.wait_until(LEFT_OUT, |all| all.len() == files);
    // The one that could not be had: without it the rest can go.
    assert!(!app.find(MAIN).unwrap()[0].enabled);
    app.click_on(&remove[1], Button::Left).unwrap();
    app.wait_until(LEFT_OUT, |all| all.len() == files - 1);
    assert!(focused(&app.find(TEXT).unwrap()));
    picture(&mut app, "forward-photo-edit.png");
    app.click(MAIN).unwrap();
    closed(&mut app);
    open(&mut app, "Bram Hale");
    app.wait_until(WORDS, |all| {
        texts(all)
            .last()
            .is_some_and(|last| last.starts_with("look"))
    });
}
