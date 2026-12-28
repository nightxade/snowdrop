//! Whoever sends a message sees it: the list goes to its end, wherever the reader was, and stays
//! there while the message is on its way and once it is sent.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{
    COMPOSER, WORDS, demo, demo_with, ends_with, fill, first_space, newest_is_seen, open,
    scroll_until, texts,
};
use serde_json::json;
use snowdrop_journey::{App, Display, Key, Modifiers, Node};

const PENDING: &str = ".message-row.data-pending";

fn key(app: &App<'_>, key: impl Into<Key>) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

fn slow(app: &mut App<'_>, ms: u32) {
    app.happens(&json!({"what": "slow", "call": "send", "ms": ms}));
}

/// A chat longer than the window, at its end.
fn long_chat(display: &Display) -> App<'_> {
    let mut app = demo(display);
    open(&mut app, "Priya Castellan");
    fill(&mut app, "dm-priya", 40);
    newest_is_seen(&mut app, "filler 40");
    app
}

fn type_and_enter(app: &mut App<'_>, text: &str) {
    app.click(COMPOSER).unwrap();
    app.display.type_text(text).unwrap();
    key(app, Key::ENTER);
}

/// It is seen while it is on its way, and after.
#[track_caller]
fn sent_and_seen(app: &mut App<'_>, text: &str) -> f64 {
    newest_is_seen(app, text);
    app.wait_until(PENDING, <[Node]>::is_empty);
    newest_is_seen(app, text)
}

#[test]
fn a_message_is_sent_and_the_user_can_write_on() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    type_and_enter(&mut app, "hello from the journey");
    sent_and_seen(&mut app, "hello from the journey");
    assert!(app.wait_for(COMPOSER).focused);
}

#[test]
fn messages_sent_in_a_long_chat_are_seen_at_once_and_after_the_answer() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display);
    // While the list still moves, and long after.
    for (at, ms) in [0, 120, 1200].into_iter().enumerate() {
        slow(&mut app, ms);
        let text = format!("answered after {at}");
        type_and_enter(&mut app, &text);
        sent_and_seen(&mut app, &text);
    }
}

#[test]
fn a_reader_further_up_comes_down_to_what_they_send() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display);
    for (lines, text) in [(-2, "from a little way up"), (-60, "from far up")] {
        app.hover(".sd-message-pane").unwrap();
        let end = app.find(WORDS).unwrap().pop().unwrap().y;
        display.scroll(lines).unwrap();
        app.wait_until(WORDS, |all| {
            all.last()
                .is_none_or(|last| last.y > end + 20.0 || last.y < end)
        });
        type_and_enter(&mut app, text);
        sent_and_seen(&mut app, text);
    }
}

#[test]
fn several_messages_in_a_row_end_on_the_last() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display);
    for ms in [0, 1000] {
        slow(&mut app, ms);
        app.click(COMPOSER).unwrap();
        for number in 1..=3 {
            display.type_text(&format!("quick {ms} {number}")).unwrap();
            key(&app, Key::ENTER);
        }
        sent_and_seen(&mut app, &format!("quick {ms} 3"));
    }
}

#[test]
fn a_tall_draft_leaves_the_end_in_view_and_is_sent() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display);
    let low = app.wait_for(COMPOSER).height;
    for ms in [0, 1000] {
        slow(&mut app, ms);
        app.click(COMPOSER).unwrap();
        let before = app.find(WORDS).unwrap().pop().unwrap().text.unwrap();
        for number in 1..=5 {
            display.type_text(&format!("line {number}")).unwrap();
            display.key(Key::ENTER, Modifiers::SHIFT).unwrap();
        }
        display.type_text(&format!("last line {ms}")).unwrap();
        app.wait_until(COMPOSER, |field| field[0].height > low * 3.0);
        newest_is_seen(&mut app, &before);
        key(&app, Key::ENTER);
        let sent = format!("line 1\nline 2\nline 3\nline 4\nline 5\nlast line {ms}");
        sent_and_seen(&mut app, &sent);
    }
}

#[test]
fn a_picture_is_seen_with_what_is_said_about_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["copied-picture"]);
    open(&mut app, "Priya Castellan");
    fill(&mut app, "dm-priya", 40);
    newest_is_seen(&mut app, "filler 40");
    for ms in [0, 1000] {
        slow(&mut app, ms);
        app.click(COMPOSER).unwrap();
        display.key('v', Modifiers::CTRL).unwrap();
        app.wait_until(".sd-attachment-tray .", |parts| !parts.is_empty());
        let text = format!("with a picture {ms}");
        type_and_enter(&mut app, &text);
        app.wait_until(WORDS, ends_with(&text));
        app.wait_until(PENDING, <[Node]>::is_empty);
        // The picture is below the words.
        let below = std::cell::Cell::new(0.0);
        let tile = app.wait_until(".media-tile", |tiles| {
            let still = tiles
                .last()
                .is_some_and(|tile| (tile.y - below.get()).abs() < 0.5);
            below.set(tiles.last().map_or(0.0, |tile| tile.y));
            still
        });
        let tile = tile.last().unwrap();
        let field = app.wait_for(COMPOSER);
        assert!(tile.y + tile.height <= field.y, "{tile:?} {field:?}");
    }
}

#[test]
fn a_reply_over_a_slow_answer_is_seen() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display);
    slow(&mut app, 1000);
    app.click(COMPOSER).unwrap();
    key(&app, Key::ESCAPE);
    app.wait_until(".message-row.data-current", |row| {
        row.iter().any(|row| row.focused)
    });
    key(&app, 'r');
    app.wait_for(".sd-reply-bar");
    type_and_enter(&mut app, "replying slowly");
    sent_and_seen(&mut app, "replying slowly");
}

#[test]
fn an_answer_from_where_the_new_messages_begin_is_seen() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    // Far above the end, and a few rows above it.
    for (count, ms) in [(70, 0), (3, 1000)] {
        open(&mut app, "Priya Castellan");
        app.happens(&json!({
            "what": "message", "chat": "dm-ines", "text": "while away", "count": count
        }));
        slow(&mut app, ms);
        open(&mut app, "Ines Okafor");
        app.wait_for(".sd-new-divider");
        let text = format!("answering {count}");
        type_and_enter(&mut app, &text);
        sent_and_seen(&mut app, &text);
    }
}

#[test]
fn a_message_among_long_ones_and_pictures_is_seen() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    let long = "A longer message that wraps over several lines, as they do. ".repeat(6);
    for number in 1..=36 {
        let mut what =
            json!({"what": "message", "chat": "dm-priya", "text": format!("rich {number}")});
        match number % 6 {
            1 => what["text"] = json!(long.trim()),
            3 => what["picture"] = json!("plain"),
            5 => what["picture"] = json!("of_unknown_size"),
            _ => {}
        }
        app.happens(&what);
    }
    newest_is_seen(&mut app, "rich 36");
    slow(&mut app, 1000);
    type_and_enter(&mut app, "into all that");
    sent_and_seen(&mut app, "into all that");
    // After a look further up.
    app.hover(".sd-message-pane").unwrap();
    display.scroll(-5).unwrap();
    app.wait_until(WORDS, |all| {
        !ends_with("into all that")(all) || all.last().unwrap().y > 700.0
    });
    scroll_until(&mut app, 3, WORDS, |all| {
        all.last().is_some_and(|last| last.y < 700.0) && ends_with("into all that")(all)
    });
    newest_is_seen(&mut app, "into all that");
    type_and_enter(&mut app, "back from up there");
    sent_and_seen(&mut app, "back from up there");
}

#[test]
fn a_message_in_a_chat_with_a_long_past_is_seen() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["long"]);
    app.happens(&json!({"what": "slow", "call": "history", "ms": 300}));
    slow(&mut app, 1000);
    first_space(&mut app);
    open(&mut app, "Orchard · Engineering");
    app.wait_until(WORDS, |all| all.len() > 5);
    type_and_enter(&mut app, "into the long past");
    sent_and_seen(&mut app, "into the long past");
}

#[test]
fn a_message_is_seen_at_every_zoom_with_the_same_room_below() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display);
    let gap = newest_is_seen(&mut app, "filler 40");
    let test = |app: &mut App<'_>, percent: u32| {
        let text = format!("sent at {percent}");
        type_and_enter(app, &text);
        let now = sent_and_seen(app, &text);
        let expected = gap * f64::from(percent) / 100.0;
        assert!(
            (now - expected).abs() <= 3.0,
            "{percent}%: {now} for {expected}"
        );
    };
    let zoom = |app: &mut App<'_>, key: char, percent: &str| {
        display.key(key, Modifiers::CTRL).unwrap();
        app.wait_until(".zoom-level", |level| texts(level) == [percent]);
    };
    test(&mut app, 100);
    for percent in [110, 125, 150, 175, 200] {
        zoom(&mut app, '+', &format!("{percent}%"));
        test(&mut app, percent);
    }
    display.key('0', Modifiers::CTRL).unwrap();
    app.wait_until(".zoom-level", |level| texts(level) == ["100%"]);
    for percent in [90, 80, 75, 67] {
        zoom(&mut app, '-', &format!("{percent}%"));
        test(&mut app, percent);
    }
}

#[test]
fn after_many_messages_of_two_lines_the_end_is_the_end() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    app.happens(&json!({
        "what": "message", "chat": "dm-priya", "text": "first line\nsecond line", "count": 60
    }));
    let before = newest_is_seen(&mut app, "first line\nsecond line 60");
    type_and_enter(&mut app, "after the two-line rows");
    let after = sent_and_seen(&mut app, "after the two-line rows");
    assert!((before - after).abs() <= 1.0, "{before} {after}");
}

#[test]
fn a_chat_opened_again_is_at_its_very_end() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Ines Okafor");
    fill(&mut app, "dm-ines", 30);
    let before = newest_is_seen(&mut app, "filler 30");
    open(&mut app, "Priya Castellan");
    fill(&mut app, "dm-priya", 30);
    open(&mut app, "Ines Okafor");
    let after = newest_is_seen(&mut app, "filler 30");
    assert!((before - after).abs() <= 1.0, "{before} {after}");
}
