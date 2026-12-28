//! The boxed layout, which looks like a program in a terminal.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::collections::BTreeSet;

use common::{ROW, demo, demo_with, first_space, open, picture, texts};
use snowdrop_journey::{App, Display, Key, Modifiers, Node};

const STATUS: &str = ".sd-status-line .status-item";
const TITLE: &str = ".pane-title";
/// At least this is free around a panel over the rest.
const INSET: f64 = 4.0;
/// What is measured is inside of the border and what is free along it, which is no more than this.
const INSIDE: f64 = 12.0;

fn bottom(node: &Node) -> f64 {
    node.y + node.height
}

fn right(node: &Node) -> f64 {
    node.x + node.width
}

fn one(app: &mut App<'_>, selector: &str) -> Node {
    app.wait_until(selector, |all| all.len() == 1).remove(0)
}

#[test]
fn every_part_has_a_border_with_its_title_in_it() {
    let display = Display::start(1280, 800).unwrap();
    let mut app = demo_with(&display, &["tui"]);
    app.wait_until(TITLE, |all| {
        texts(all) == ["spaces", "chats", "you", "chat"]
    });
    picture(&mut app, "tui-start.png");
    open(&mut app, "Priya Castellan");
    app.wait_until(TITLE, |all| {
        texts(all) == ["spaces", "chats", "you", "Priya Castellan", "message"]
    });
    picture(&mut app, "tui-chat.png");
    for (pane, says) in [
        (".sd-rail", "spaces"),
        (".sd-sidebar", "chats"),
        (".sd-user-panel", "you"),
        (".chat-box", "Priya Castellan"),
        (".sd-composer", "message"),
    ] {
        let pane = one(&mut app, pane);
        let titles = app.find(TITLE).unwrap();
        let title = titles.iter().find(|t| t.text.as_deref() == Some(says));
        let title = title.unwrap();
        let is_across = title.y < pane.y + 1.0 && bottom(title) > pane.y;
        assert!(is_across, "{says} is not in the border: {title:?} {pane:?}");
        assert!(title.x > pane.x && right(title) < right(&pane));
    }
    let status = one(&mut app, ".sd-status-line");
    let whole = one(&mut app, ".sd-app");
    let is_last = (bottom(&whole) - bottom(&status)).abs() < 4.0;
    let is_across = whole.width - status.width < 2.0 * INSIDE;
    assert!(is_last && is_across, "{status:?} {whole:?}");
    let says = app.find(STATUS).unwrap();
    let says = texts(&says);
    assert_eq!((says[0], says[2]), ("Priya Castellan", "online"));
    assert!(says[1].ends_with(" unread"));
}

#[test]
fn messages_sit_in_columns() {
    let display = Display::start(1280, 800).unwrap();
    let mut app = demo_with(&display, &["tui"]);
    open(&mut app, "Priya Castellan");
    let rows = app.wait_until(".message-row", |rows| rows.len() > 6).len();
    for column in [".author-column", ".message-row .body"] {
        let all = app.find(column).unwrap();
        let lefts: BTreeSet<_> = all.iter().map(|part| format!("{:.0}", part.x)).collect();
        assert!(lefts.len() == 1 && all.len() >= rows, "{column}: {lefts:?}");
    }
    // What it answers is over the text.
    let quote = app.find(".quote .quote-corner").unwrap().remove(0);
    let text = app.find(".message-row .body").unwrap().remove(0);
    assert!((quote.x - text.x).abs() < 2.0, "{quote:?} {text:?}");
    // It says who and what that is.
    let who = app.find(".quote .quote-name").unwrap().remove(0);
    let what = app.find(".quote .quote-text").unwrap().remove(0);
    assert!(who.text.unwrap().ends_with(':') && who.width > 0.0);
    assert!(!what.text.unwrap().is_empty() && what.width > 0.0);
    // Every message says when it was and who wrote it, not only the first of several.
    assert!(app.find(".message-row .time").unwrap().len() >= rows);
    assert!(
        app.find(".sd-message-status")
            .unwrap()
            .iter()
            .any(|came| { matches!(came.text.as_deref(), Some("✓" | "✓✓" | "○")) })
    );
    let brackets = app.find(".sd-conversation-row .badge .").unwrap();
    first_space(&mut app);
    let in_space = app.find(".sd-conversation-row .badge .").unwrap();
    let says: String = texts(&brackets)
        .into_iter()
        .chain(texts(&in_space))
        .collect();
    assert!(says.contains("[1]"), "{says}");
}

#[test]
fn the_ways_through_the_messages_are_chips_in_the_corners() {
    let display = Display::start(1280, 800).unwrap();
    let mut app = demo_with(&display, &["tui"]);
    first_space(&mut app);
    open(&mut app, "Orchard · Engineering");
    app.wait_until(TITLE, |all| texts(all).contains(&"members"));
    picture(&mut app, "tui-group.png");
    app.hover(".chat-box").unwrap();
    app.scroll_until(-8, ".sd-jump-to-present", |all| !all.is_empty());
    let chip = one(&mut app, ".sd-jump-to-present");
    let pane = one(&mut app, ".chat-box");
    picture(&mut app, "tui-chips.png");
    assert!(chip.width < 200.0 && chip.height < 40.0, "{chip:?}");
    assert!(right(&pane) - right(&chip) < 40.0 && bottom(&pane) - bottom(&chip) < 40.0);
}

#[test]
fn it_changes_while_the_window_is_open_and_the_focus_stays() {
    let display = Display::start(1280, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    app.click(".composer-text").unwrap();
    display.type_text("still here").unwrap();
    app.wait_until(".composer-text", |all| texts(all) == ["still here"]);
    for boxed in [true, false] {
        display.key('k', Modifiers::CTRL).unwrap();
        app.wait_until(".palette-input", |all| {
            all.iter().any(|field| field.focused)
        });
        display.type_text(">tui layout").unwrap();
        app.wait_until(".palette-item .", |all| {
            texts(all).contains(&"Toggle TUI layout")
        });
        display.key(Key::ENTER, Modifiers::NONE).unwrap();
        app.wait_until(STATUS, |all| all.is_empty() != boxed);
        app.wait_until(TITLE, |all| all.is_empty() != boxed);
        app.wait_until(".composer-text", |all| {
            all.iter().any(|field| field.focused) && texts(all) == ["still here"]
        });
        let header = one(&mut app, ".sd-chat-header");
        let log = one(&mut app, ".sd-message-log");
        let is_above = bottom(&header) <= log.y + 1.0;
        assert!(
            is_above && log.width - header.width < 2.0 * INSIDE,
            "{header:?} {log:?}"
        );
    }
    picture(&mut app, "tui-and-back.png");
    assert!(!app.find(ROW).unwrap().is_empty());
}

#[test]
fn over_a_narrow_window_the_panels_are_boxes_too() {
    let display = Display::start(860, 800).unwrap();
    let mut app = demo_with(&display, &["tui"]);
    open(&mut app, "Allotment Plot 14");
    app.click(".sd-member-toggle").unwrap();
    // It slides in from the right.
    app.wait_for(".sheet-layer .sd-members");
    picture(&mut app, "tui-sheet.png");
    let whole = one(&mut app, ".sd-app");
    let sheet = app.wait_until(".sheet-layer .sd-members", |all| {
        all.iter()
            .any(|sheet| right(sheet) <= right(&whole) - INSET)
    });
    picture(&mut app, "tui-sheet.png");
    let (sheet, title) = (&sheet[0], app.find(".sheet-layer .pane-title").unwrap());
    assert_eq!(texts(&title), ["members"]);
    assert!(title[0].y >= whole.y && sheet.y >= whole.y + INSET);
    assert!(bottom(&whole) - bottom(sheet) >= INSET);
}

#[test]
fn vims_mode_is_on_the_line_below() {
    const MODE: &str = ".sd-status-line .sd-vim-mode";
    let display = Display::start(1280, 800).unwrap();
    let mut app = demo_with(&display, &["tui", "vim"]);
    open(&mut app, "Priya Castellan");
    app.click(common::COMPOSER).unwrap();
    app.wait_until(MODE, |mode| texts(mode) == ["INSERT"]);
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(MODE, |mode| texts(mode) == ["NORMAL"]);
    picture(&mut app, "tui-vim.png");
}

/// The messages have room around them here, so the newest is never quite at the end.
#[test]
fn a_chat_that_is_opened_is_read() {
    let display = Display::start(1280, 800).unwrap();
    let mut app = demo_with(&display, &["tui"]);
    app.happens(&serde_json::json!({
        "what": "message", "chat": "dm-priya", "text": "news", "count": 2,
    }));
    let is_unread = |app: &mut App<'_>, unread: bool| {
        app.wait_until(".sd-conversation-row.data-unread .title", |all| {
            texts(all).contains(&"Priya Castellan") == unread
        });
    };
    is_unread(&mut app, true);
    open(&mut app, "Priya Castellan");
    is_unread(&mut app, false);
}
