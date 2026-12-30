//! The boxed layout, which looks like a program in a terminal.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::Cell;
use std::collections::BTreeSet;

use common::{COMPOSER, ROW, demo, demo_with, first_space, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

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
    // A picture is no wider than 48 characters of the window's text, each 0.6 of 10.8 px.
    let shown = app.wait_until(".media-grid", |all| all.iter().any(|one| one.width > 0.0));
    let widest = shown.iter().map(|one| one.width).fold(0.0, f64::max);
    assert!((widest - 311.0).abs() < 4.0, "{widest}");
    // The members have room beside them, and the time begins where the message does.
    let members = one(&mut app, ".sd-members");
    let list = one(&mut app, ".member-list");
    assert!(
        (list.x - members.x - 7.2).abs() < 1.5,
        "{list:?} {members:?}"
    );
    let gutter = app.find(".message-row .gutter").unwrap().remove(0);
    let time = app.find(".message-row .gutter .time").unwrap().remove(0);
    assert!((time.x - gutter.x).abs() < 1.0, "{time:?} {gutter:?}");
    let headings = app.find(".sd-section-header .").unwrap();
    assert!(texts(&headings).contains(&"Teams"), "{headings:?}");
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

/// A space is written out, with the number of mentions in it beside its name.
#[test]
fn the_spaces_have_whole_names_and_their_mentions() {
    let display = Display::start(1280, 800).unwrap();
    let mut app = demo_with(&display, &["tui"]);
    let rail = one(&mut app, ".sd-rail");
    let badges = app.wait_until(".rail-item .badge", |all| !all.is_empty());
    let names = app.find(".rail-item .tile-name").unwrap();
    picture(&mut app, "tui-rail.png");
    for badge in &badges {
        let name = names.iter().find(|name| (name.y - badge.y).abs() < 10.0);
        let name = name.unwrap();
        assert!(
            right(name) <= badge.x && right(badge) < right(&rail),
            "{name:?} {badge:?}"
        );
    }
}

/// What just opened, once it is where it stays: it can be there before it has its place.
#[track_caller]
fn opened(app: &mut App<'_>, selector: &str) -> Node {
    let before = Cell::new(None);
    app.wait_until(selector, |all| {
        let now = all.first().map(|node| (node.x, node.y));
        now.is_some_and(|(x, y)| x > 0.0 && y > 0.0) && before.replace(now) == now
    })
    .remove(0)
}

/// There is a line not far above `node`, whose own place is inside of what is free around it.
#[track_caller]
fn has_border(app: &mut App<'_>, node: &Node) {
    let middle = node.x + node.width / 2.0;
    let above = (0..10).map(|by| app.colour((middle, node.y - f64::from(by))).unwrap());
    let above: Vec<_> = above.collect();
    // It can be between two pixels. The rest of it is dark.
    let lines = above.iter().filter(|colour| colour.0 > 100).count();
    assert!((1..=2).contains(&lines), "{above:?}");
}

/// Menus and what opens from the composer have a thin border instead of a shadow.
#[test]
fn what_opens_has_a_border_and_low_rows() {
    let display = Display::start(1280, 800).unwrap();
    let mut app = demo_with(&display, &["tui"]);
    open(&mut app, "Priya Castellan");
    let row = app.wait_for(".sd-conversation-row.data-selected .title");
    app.click_on(&row, Button::Right).unwrap();
    let list = opened(&mut app, ".menu-list");
    picture(&mut app, "tui-menu.png");
    has_border(&mut app, &list);
    let items = app.find(".menu-item").unwrap();
    assert!(items[2].y - items[1].y < 26.0, "{:?}", &items[1..3]);
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".menu-list", <[Node]>::is_empty);
    for (button, panel, shot) in [
        (".composer-emoji", ".emoji-picker", "tui-emoji.png"),
        (".composer-stickers", ".sticker-panel", "tui-stickers.png"),
    ] {
        app.click(button).unwrap();
        let shown = opened(&mut app, panel);
        picture(&mut app, shot);
        has_border(&mut app, &shown);
        display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
        app.wait_until(panel, <[Node]>::is_empty);
    }
    app.click(COMPOSER).unwrap();
    display.type_text(":smi").unwrap();
    let all = app.wait_until(".suggestion", |all| all.len() > 2);
    picture(&mut app, "tui-suggestions.png");
    assert!(all[1].y - all[0].y < 24.0, "{:?}", &all[..2]);
    display.key('a', Modifiers::CTRL).unwrap();
    display.key(Key::BACKSPACE, Modifiers::NONE).unwrap();
    display.key(',', Modifiers::CTRL).unwrap();
    let preview = app.wait_for(".look-preview");
    app.wait_until(TITLE, |all| {
        let title = all.iter().find(|t| t.text.as_deref() == Some("preview"));
        title.is_some_and(|title| title.y < preview.y && bottom(title) < preview.y)
    });
    picture(&mut app, "tui-settings.png");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".settings", <[Node]>::is_empty);
    display.key('k', Modifiers::CTRL).unwrap();
    app.wait_for(".palette-list");
    picture(&mut app, "tui-switcher.png");
}
