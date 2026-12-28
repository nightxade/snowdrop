//! While the messages of the time away come in, the list of chats holds still.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::time::Duration;

use common::{ROW, demo, demo_with, item, narrow, open, row, texts, wide};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Node};

const TITLES: &str = ".sd-conversation-row .title";
const LINES: &str = ".sd-conversation-row .preview";
const TILES: &str = ".rail-item.hue";
const TROUBLE: &str = ".banner.trouble";

/// The spaces of the demo, as they are on the rail.
const CLIMBING: usize = 1;
const FAMILY: usize = 2;

fn arrives(app: &mut App<'_>, chat: &str, text: &str, count: u32) {
    app.happens(&json!({"what": "message", "chat": chat, "text": text, "count": count}));
}

/// The titles from the top, and which of the rows have something new.
fn seen(app: &mut App<'_>) -> (Vec<String>, Vec<bool>) {
    let titles = app.find(TITLES).unwrap();
    let rows = app.find(ROW).unwrap();
    (
        texts(&titles).into_iter().map(str::to_owned).collect(),
        rows.iter().map(|row| has(row, "data-unread")).collect(),
    )
}

fn has(node: &Node, class: &str) -> bool {
    node.classes.iter().any(|c| c == class)
}

/// Every row says so but the requests, which say that they are.
fn all_load(lines: &[Node]) -> bool {
    let lines = texts(lines);
    let load = lines.iter().filter(|line| **line == "Loading…").count();
    let requests = lines
        .iter()
        .filter(|line| **line == "Message request")
        .count();
    load >= 8 && load + requests == lines.len()
}

fn none_loads(lines: &[Node]) -> bool {
    !lines.is_empty() && !texts(lines).contains(&"Loading…")
}

/// Longer than it takes to take silence for the end, where nobody says when that is.
fn a_pause() {
    std::thread::sleep(Duration::from_millis(1800));
}

fn choose(app: &mut App<'_>, on: &Node, entry: &str) {
    app.click_on(on, Button::Right).unwrap();
    let entry = item(app, entry);
    app.click_on(&entry, Button::Left).unwrap();
}

#[test]
fn the_list_holds_still_until_everything_is_there() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["catching-up"]);
    app.wait_until(LINES, all_load);
    let before = seen(&mut app);
    for (chat, who) in [
        ("dm-rafferty", "Rafferty"),
        ("dm-oren", "Oren"),
        ("dm-priya", "Priya"),
    ] {
        arrives(&mut app, chat, &format!("backlog from {who}"), 4);
        a_pause();
        assert_eq!(seen(&mut app), before);
        assert!(all_load(&app.find(LINES).unwrap()));
    }
    // Neither does it move while the window has no room for it.
    narrow(&mut app);
    app.wait_until(ROW, <[Node]>::is_empty);
    wide(&mut app);
    app.wait_until(ROW, |rows| !rows.is_empty());
    assert_eq!(seen(&mut app), before);

    app.happens(&json!({"what": "caught_up"}));
    app.wait_until(LINES, none_loads);
    let lines = app.find(LINES).unwrap();
    for who in ["Rafferty", "Oren", "Priya"] {
        let newest = format!("backlog from {who} 4");
        assert!(
            texts(&lines).iter().any(|line| line.contains(&newest)),
            "{newest}"
        );
    }
    assert_ne!(seen(&mut app), before);
}

#[test]
fn a_brief_loss_of_the_connection_is_caught_up_with_too() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    app.wait_until(LINES, none_loads);
    app.happens(&json!({"what": "connection", "status": "connecting"}));
    app.wait_for(TROUBLE);
    assert!(none_loads(&app.find(LINES).unwrap()));
    app.happens(&json!({"what": "connection", "status": "online"}));
    app.wait_until(LINES, all_load);
    app.wait_until(LINES, none_loads);
    assert!(app.find(TROUBLE).unwrap().is_empty());
}

#[test]
fn a_tile_stays_dark_for_what_the_list_does_not_show_yet() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["catching-up"]);
    let climbing = |app: &mut App<'_>| app.find(TILES).unwrap().swap_remove(CLIMBING);
    let tile = climbing(&mut app);
    choose(&mut app, &tile, "Mark all as read");
    app.wait_until(TILES, |all| !has(&all[CLIMBING], "data-unread"));
    arrives(&mut app, "crux", "held for later", 1);
    a_pause();
    assert!(!has(&climbing(&mut app), "data-unread"));
    app.happens(&json!({"what": "caught_up"}));
    app.wait_until(TILES, |all| has(&all[CLIMBING], "data-unread"));
}

#[test]
fn what_the_user_marks_as_read_is_so_at_once() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["catching-up"]);
    let ines = row(&mut app, "Ines Okafor");
    assert!(has(&ines, "data-unread"));
    choose(&mut app, &ines, "Mark as read");
    app.wait_until(ROW, |rows| {
        let same = rows.iter().find(|row| (row.y - ines.y).abs() < 1.0);
        same.is_some_and(|row| !has(row, "data-unread"))
    });

    let family = app.find(TILES).unwrap().swap_remove(FAMILY);
    assert!(has(&family, "data-unread"));
    choose(&mut app, &family, "Mark all as read");
    app.wait_until(TILES, |all| !has(&all[FAMILY], "data-unread"));
    app.click_on(&family, Button::Left).unwrap();
    app.wait_until(TITLES, |titles| texts(titles).contains(&"Hale Family"));
    assert!(
        app.find(ROW)
            .unwrap()
            .iter()
            .all(|row| !has(row, "data-unread"))
    );
}

#[test]
fn a_chat_read_without_a_connection_is_read_on_the_phone_later() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    app.wait_until(LINES, none_loads);
    app.happens(&json!({"what": "gone"}));
    app.wait_for(TROUBLE);
    let taken = |app: &mut App<'_>| {
        app.happens(&json!({"what": "reads_taken"}))
            .as_u64()
            .unwrap()
    };
    let before = taken(&mut app);
    open(&mut app, "Ines Okafor");
    app.wait_until(
        ".sd-conversation-row.data-selected.data-unread",
        <[Node]>::is_empty,
    );
    a_pause();
    assert_eq!(taken(&mut app), before);
    app.happens(&json!({"what": "back"}));
    app.wait_until(TROUBLE, <[Node]>::is_empty);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while taken(&mut app) == before {
        assert!(
            std::time::Instant::now() < deadline,
            "the phone never hears of it"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_connection_that_was_given_up_says_what_is_wrong() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    app.happens(&json!({"what": "connection", "status": "error"}));
    app.wait_until(".banner.trouble .banner-text", |all| {
        texts(all).first().is_some_and(|says| {
            says.contains("Lost the connection") && !says.contains("couldn't complete")
        })
    });
}
