//! What is written but not sent yet: it waits in its chat as it was left, and goes out as it was
//! meant.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{COMPOSER, WORDS, demo, demo_with, ends_with, fill, item, nth, open, texts};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const OFFERED: &str = ".suggestion";
const NAMES: &str = ".tray-name";
const REPLY: &str = ".sd-reply-bar";

fn key(app: &App<'_>, key: impl Into<Key>) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

#[track_caller]
fn says(app: &mut App<'_>, wanted: &str) {
    app.wait_until(COMPOSER, |fields| {
        nth(0, |one| one.focused && one.text.as_deref() == Some(wanted))(fields)
    });
}

/// Waits until the last message in the chat ends like that, and gives all of it.
fn last_message(app: &mut App<'_>, end: &str) -> String {
    let ends = |all: &[Node]| texts(all).last().is_some_and(|text| text.ends_with(end));
    let mut all = app.wait_until(WORDS, ends);
    all.pop().unwrap().text.unwrap()
}

/// Attaches the file the demo finds when the user chooses some.
fn stage(app: &mut App<'_>) {
    app.click(".composer-more").unwrap();
    let upload = item(app, "Upload a file");
    app.click_on(&upload, Button::Left).unwrap();
    app.wait_until(NAMES, |names| texts(names) == ["notes.txt"]);
}

fn write_notes(display: &Display) {
    std::fs::write(display.folder().join("notes.txt"), "Bring boots.").unwrap();
}

/// Goes to another chat and comes back.
fn away_and_back(app: &mut App<'_>, chat: &str) {
    open(app, "Ines Okafor");
    app.wait_until(NAMES, <[Node]>::is_empty);
    open(app, chat);
}

#[test]
fn a_file_waits_beside_the_text_and_goes_out_once() {
    let display = Display::start(1200, 800).unwrap();
    write_notes(&display);
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    display.type_text("here it is").unwrap();
    says(&mut app, "here it is");
    stage(&mut app);
    away_and_back(&mut app, "Priya Castellan");
    app.wait_until(NAMES, |names| texts(names) == ["notes.txt"]);
    assert_eq!(app.wait_for(COMPOSER).text.unwrap(), "here it is");
    app.click(COMPOSER).unwrap();
    key(&app, Key::ENTER);
    last_message(&mut app, "here it is");
    app.wait_until(NAMES, <[Node]>::is_empty);
    app.wait_until(".message-row .file-name", ends_with("notes.txt"));
    away_and_back(&mut app, "Priya Castellan");
    assert_eq!(app.find(NAMES).unwrap(), []);
    assert_eq!(app.wait_for(COMPOSER).text.unwrap(), "");
    // One that is taken out leaves the user where they write.
    stage(&mut app);
    app.click(".tray-remove").unwrap();
    app.wait_until(NAMES, <[Node]>::is_empty);
    says(&mut app, "");
}

#[test]
fn a_file_that_did_not_go_out_is_sent_again() {
    let display = Display::start(1200, 800).unwrap();
    write_notes(&display);
    let mut app = demo(&display);
    open(&mut app, "Annika Moreau");
    stage(&mut app);
    key(&app, Key::ENTER);
    // Her safety number changed. The user looks at it later.
    app.wait_until(".modal-header .title", |titles| !titles.is_empty());
    key(&app, Key::ESCAPE);
    app.wait_until(".modal", <[Node]>::is_empty);
    let file = ".message-row .file-name";
    app.wait_until(file, ends_with("notes.txt"));
    let count = app.find(file).unwrap().len();
    app.happens(&json!({"what": "slow", "call": "send", "ms": 1500}));
    let actions = app.wait_until(".note-action", |all| texts(all).contains(&"Retry"));
    let is_retry = |node: &&Node| node.text.as_deref() == Some("Retry");
    let retry = actions.iter().find(is_retry).unwrap();
    app.click_on(retry, Button::Left).unwrap();
    app.wait_until(".message-row.data-pending", |rows| rows.len() == 1);
    assert_eq!(app.find(file).unwrap().len(), count);
    app.wait_until(".message-row.data-pending", <[Node]>::is_empty);
    assert_eq!(app.find(file).unwrap().len(), count);
}

#[test]
fn a_mention_that_was_picked_stays_one_and_a_typed_name_becomes_none() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Allotment Plot 14");
    display.type_text("hi @").unwrap();
    app.wait_until(OFFERED, |rows| !rows.is_empty());
    key(&app, Key::TAB);
    app.wait_until(OFFERED, <[Node]>::is_empty);
    let draft = app.wait_for(COMPOSER).text.unwrap();
    let name = draft.strip_prefix("hi ").unwrap().trim().to_owned();
    away_and_back(&mut app, "Allotment Plot 14");
    app.click(COMPOSER).unwrap();
    display.key(Key::END, Modifiers::CTRL).unwrap();
    display.type_text("there").unwrap();
    key(&app, Key::ENTER);
    // As a mention is drawn, and not as the text would be.
    assert_eq!(
        last_message(&mut app, "there"),
        format!("hi \u{a0}{name}\u{a0} there")
    );

    display.type_text(&format!("by hand {name} ")).unwrap();
    key(&app, Key::ESCAPE);
    away_and_back(&mut app, "Allotment Plot 14");
    app.click(COMPOSER).unwrap();
    display.key(Key::END, Modifiers::CTRL).unwrap();
    display.type_text("plain").unwrap();
    key(&app, Key::ENTER);
    assert_eq!(
        last_message(&mut app, "plain"),
        format!("by hand {name} plain")
    );
}

#[test]
fn what_is_offered_goes_when_the_user_goes_elsewhere() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Allotment Plot 14");
    display.type_text("@").unwrap();
    app.wait_until(OFFERED, |rows| !rows.is_empty());
    let field = app.wait_for(COMPOSER);
    let words = app.find(WORDS).unwrap();
    // The list covers the newest ones.
    let list = app.find(OFFERED).unwrap();
    let above = words
        .iter()
        .rfind(|w| w.y + w.height < list[0].y - 10.0 && w.y > 120.0);
    app.click_on(above.unwrap(), Button::Left).unwrap();
    app.wait_until(OFFERED, <[Node]>::is_empty);
    app.wait_until(COMPOSER, nth(0, |one| !one.focused));
    assert_eq!(app.wait_for(COMPOSER).text, field.text);
}

#[test]
fn escape_on_the_way_out_of_an_answer_takes_it_back() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    app.happens(&json!({"what": "message", "chat": "dm-priya", "text": "incoming"}));
    app.wait_until(WORDS, ends_with("incoming"));
    app.click(COMPOSER).unwrap();
    key(&app, Key::ESCAPE);
    app.wait_until(".message-row.data-current", nth(0, |one| one.focused));
    key(&app, 'r');
    app.wait_for(REPLY);
    says(&mut app, "");
    display.key(Key::TAB, Modifiers::SHIFT).unwrap();
    app.wait_until(".sd-reply-bar .", |all| all.iter().any(|node| node.focused));
    key(&app, Key::ESCAPE);
    app.wait_until(REPLY, <[Node]>::is_empty);
}

#[test]
fn the_wheel_over_a_picker_does_not_turn_the_chat_behind_them() {
    let display = Display::start(1200, 600).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    fill(&mut app, "dm-priya", 40);
    common::newest_is_seen(&mut app, "filler 40");
    app.hover(".sd-message-pane").unwrap();
    display.scroll(-4).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    app.click(".composer-stickers").unwrap();
    let cells = app.wait_until(".sd-sticker-cell", |cells| cells.len() > 4);
    let words = app.find(WORDS).unwrap();
    app.hover_on(&cells[1]).unwrap();
    display.scroll(3).unwrap();
    // There is room for all of them here, so that nothing moves at all.
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(app.find(WORDS).unwrap(), words);
    // Page Down goes to the next pack, with the keyboard.
    key(&app, Key::PAGE_DOWN);
    app.wait_until(".sd-sticker-picker .", |all| all.iter().any(|n| n.focused));
    key(&app, Key::ESCAPE);
    app.wait_until(".sd-sticker-picker", <[Node]>::is_empty);
    // Of the emoji there are more.
    app.click(".composer-emoji").unwrap();
    let cells = app.wait_until(".emoji-choice", |cells| cells.len() > 20);
    app.hover_on(&cells[12]).unwrap();
    display.scroll(3).unwrap();
    app.wait_until(".emoji-choice", |now| now[12] != cells[12]);
    assert_eq!(app.find(WORDS).unwrap(), words);
}

/// The field, then its buttons from left to right.
fn in_a_row(app: &mut App<'_>) {
    open(app, "Priya Castellan");
    let mut end = 0.0;
    for part in [
        ".composer-scroller",
        ".composer-stickers",
        ".composer-emoji",
        ".composer-more",
    ] {
        let part = app.wait_for(part);
        assert!(part.x >= end - 1.0, "{part:?} begins before {end}");
        end = part.x + part.width;
    }
    app.click(".composer-more").unwrap();
    app.wait_until(".menu-item .text", |all| {
        texts(all) == ["Upload a file", "Voice message"]
    });
    key(app, Key::ESCAPE);
    app.wait_until(".menu-list", <[Node]>::is_empty);
    // Only a group has polls, and there is no voice message beside a draft.
    open(app, "Book Nook");
    app.click(COMPOSER).unwrap();
    app.display.type_text("a").unwrap();
    says(app, "a");
    app.click(".composer-more").unwrap();
    app.wait_until(".menu-item .text", |all| {
        texts(all) == ["Upload a file", "Poll"]
    });
}

#[test]
fn the_buttons_are_right_of_the_field() {
    let display = Display::start(1200, 800).unwrap();
    in_a_row(&mut demo(&display));
}

#[test]
fn the_buttons_are_right_of_the_field_in_the_boxed_layout() {
    let display = Display::start(1200, 800).unwrap();
    in_a_row(&mut demo_with(&display, &["tui"]));
}
