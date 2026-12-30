//! What arrives in the open chat: whether the reader is taken along, whether it counts as read,
//! and whether the desktop is told.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::time::Duration;

use common::{
    COMPOSER, PANE, WORDS, demo, demo_with, ends_with, fill, first_space, newest_is_seen, open,
    texts,
};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const PILL: &str = ".sd-jump-to-present";
const UNREAD: &str = ".sd-conversation-row.data-selected.data-unread";
const ACTIVE: &str = ".demo-active";

fn arrives(app: &mut App<'_>, chat: &str, text: &str) {
    app.happens(&json!({"what": "message", "chat": chat, "text": text}));
}

/// What the desktop was told so far.
fn told(app: &mut App<'_>) -> Vec<String> {
    let all = app.happens(&json!({"what": "notified"}));
    serde_json::from_value(all).unwrap()
}

/// The desktop is told of `text`, and of nothing else than what it was told `before`.
#[track_caller]
fn is_told(app: &mut App<'_>, before: usize, text: &str) {
    let all = app.until(|app| Some(told(app)).filter(|all| all.len() > before));
    let all = all.unwrap_or_else(|| panic!("nobody is told of {text}"));
    assert!(
        all.len() == before + 1 && all[before].contains(text),
        "{all:?}"
    );
}

/// Long enough for what must not happen.
fn a_while(app: &mut App<'_>) {
    app.pass(Duration::from_millis(700));
}

fn long_chat<'a>(display: &'a Display, arguments: &[&str]) -> App<'a> {
    let mut app = demo_with(display, arguments);
    open(&mut app, "Priya Castellan");
    fill(&mut app, "dm-priya", 40);
    newest_is_seen(&mut app, "filler 40");
    app
}

fn wheel(app: &mut App<'_>, lines: i32) {
    app.hover(PANE).unwrap();
    app.display.scroll(lines).unwrap();
}

#[test]
fn a_reader_further_up_keeps_their_place_and_is_told() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display, &[]);
    wheel(&mut app, -12);
    app.wait_until(WORDS, |all| !texts(all).contains(&"filler 40"));
    // Any that is well in view.
    let held = app.find(WORDS).unwrap();
    let held = held.into_iter().find(|node| node.y > 300.0).unwrap();
    for _ in 0..3 {
        arrives(&mut app, "dm-priya", "while away");
    }
    app.wait_for(PILL);
    a_while(&mut app);
    let now = app.find(WORDS).unwrap();
    let now = now.iter().find(|node| node.text == held.text);
    assert_eq!(now.map(|node| node.y), Some(held.y));
    app.click(PILL).unwrap();
    newest_is_seen(&mut app, "while away");
    app.wait_until(PILL, <[Node]>::is_empty);
    for number in 1..=2 {
        arrives(&mut app, "dm-priya", &format!("at the end {number}"));
    }
    newest_is_seen(&mut app, "at the end 2");
}

#[test]
fn a_reader_a_little_way_up_is_never_pulled_down() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display, &[]);
    let before = app.find(WORDS).unwrap();
    wheel(&mut app, -1);
    let up = app.wait_until(WORDS, |all| (all[0].y - before[0].y).abs() > 1.0);
    let held = up.into_iter().find(|node| node.y > 300.0).unwrap();
    arrives(&mut app, "dm-priya", "below you");
    app.wait_for(PILL);
    app.wait_for(UNREAD);
    a_while(&mut app);
    let now = app.find(WORDS).unwrap();
    let now = now.iter().find(|node| node.text == held.text);
    assert_eq!(now.map(|node| node.y), Some(held.y));
    wheel(&mut app, 30);
    newest_is_seen(&mut app, "below you");
    app.wait_until(UNREAD, <[Node]>::is_empty);
    app.wait_until(PILL, <[Node]>::is_empty);
    arrives(&mut app, "dm-priya", "followed again");
    newest_is_seen(&mut app, "followed again");
}

#[test]
fn a_reader_who_goes_up_with_the_keys_is_never_pulled_down() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display, &[]);
    let pane = app.wait_for(PANE);
    let newest = app.find(WORDS).unwrap().pop().unwrap();
    app.click_on(&newest, Button::Left).unwrap();
    // Up until half of the newest message is out of view.
    let is_cut_off = |app: &mut App<'_>| {
        let all = app.find(WORDS).unwrap();
        let shown = all.iter().find(|node| node.text == newest.text);
        shown.is_none_or(|node| node.y + node.height / 2.0 > pane.y + pane.height)
    };
    let presses = (0..60).take_while(|_| {
        app.display.key(Key::UP, Modifiers::NONE).unwrap();
        !is_cut_off(&mut app)
    });
    assert!(presses.count() < 60, "the keys never moved the messages");
    let all = app.find(WORDS).unwrap();
    let held = all.into_iter().find(|node| node.y > 300.0).unwrap();
    arrives(&mut app, "dm-priya", "below you");
    app.wait_for(PILL);
    a_while(&mut app);
    let now = app.find(WORDS).unwrap();
    let now = now.iter().find(|node| node.text == held.text);
    assert_eq!(now.map(|node| node.y), Some(held.y));
}

#[test]
fn what_is_still_below_the_view_is_not_read() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display, &[]);
    wheel(&mut app, -15);
    app.wait_until(WORDS, |all| !texts(all).contains(&"filler 40"));
    arrives(&mut app, "dm-priya", "one of them");
    arrives(&mut app, "dm-priya", "the last of them");
    app.wait_for(UNREAD);
    // Nearly there, but not quite.
    app.scroll_until(1, WORDS, |all| texts(all).contains(&"filler 38"));
    a_while(&mut app);
    app.wait_for(UNREAD);
    wheel(&mut app, 30);
    newest_is_seen(&mut app, "the last of them");
    app.wait_until(UNREAD, <[Node]>::is_empty);
}

#[test]
fn what_arrives_while_the_user_is_in_another_app_is_not_read() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display, &["other-window"]);
    display.key(Key::F7, Modifiers::NONE).unwrap();
    app.wait_until(ACTIVE, <[Node]>::is_empty);
    let before = told(&mut app).len();
    arrives(&mut app, "dm-priya", "while away");
    app.wait_for(UNREAD);
    is_told(&mut app, before, "while away");
    a_while(&mut app);
    app.wait_for(UNREAD);
    display.key(Key::F7, Modifiers::NONE).unwrap();
    app.wait_for(ACTIVE);
    app.wait_until(UNREAD, <[Node]>::is_empty);
    arrives(&mut app, "dm-priya", "back again");
    a_while(&mut app);
    assert_eq!(told(&mut app).len(), before + 1);
}

#[test]
fn nobody_is_told_of_what_they_look_at() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display, &[]);
    let before = told(&mut app).len();
    arrives(&mut app, "dm-priya", "seen as it came");
    app.click(COMPOSER).unwrap();
    display.type_text("my own").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(WORDS, ends_with("my own"));
    a_while(&mut app);
    assert_eq!(told(&mut app).len(), before);
    arrives(&mut app, "dm-oren", "in another chat");
    is_told(&mut app, before, "in another chat");
    wheel(&mut app, -15);
    app.wait_for(PILL);
    arrives(&mut app, "dm-priya", "further down");
    is_told(&mut app, before + 1, "further down");
    app.click(PILL).unwrap();
    newest_is_seen(&mut app, "further down");
    arrives(&mut app, "dm-priya", "at the end again");
    a_while(&mut app);
    assert_eq!(told(&mut app).len(), before + 2);
}

#[test]
fn a_chat_behind_the_settings_or_a_picture_is_not_looked_at() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    first_space(&mut app);
    open(&mut app, "Orchard · Design Crit");
    let before = told(&mut app).len();
    // The settings.
    display.key(',', Modifiers::CTRL).unwrap();
    app.wait_until(".sd-settings", |all| !all.is_empty());
    arrives(&mut app, "orchard-design", "behind the settings");
    is_told(&mut app, before, "behind the settings");
    app.wait_for(UNREAD);
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(UNREAD, <[Node]>::is_empty);
    // The viewer.
    let shared =
        json!({"what": "message", "chat": "orchard-design", "text": "", "picture": "plain"});
    app.happens(&shared);
    let tile = app.wait_for(".media-tile.data-state-ready");
    app.click_on(&tile, Button::Left).unwrap();
    app.wait_until(".viewer", |all| all.len() == 1);
    arrives(&mut app, "orchard-design", "behind the picture");
    is_told(&mut app, before + 1, "behind the picture");
    app.wait_for(UNREAD);
}

#[test]
fn nobody_is_told_of_what_came_in_while_they_were_away() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["catching-up"]);
    for chat in ["dm-oren", "dm-ines"] {
        fill(&mut app, chat, 3);
    }
    a_while(&mut app);
    app.happens(&json!({"what": "caught_up"}));
    a_while(&mut app);
    assert_eq!(told(&mut app), [""; 0]);
    arrives(&mut app, "dm-oren", "after that");
    is_told(&mut app, 0, "after that");
    // Later once more, as after a night's sleep.
    app.happens(&json!({"what": "catching_up"}));
    fill(&mut app, "dm-ines", 3);
    a_while(&mut app);
    app.happens(&json!({"what": "caught_up"}));
    a_while(&mut app);
    arrives(&mut app, "dm-ines", "awake again");
    is_told(&mut app, 1, "awake again");
}
