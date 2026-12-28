//! Reading: what is on screen stays where it is, whatever comes, goes or grows around it.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::thread::sleep;
use std::time::Duration;

use common::{
    COMPOSER, WORDS, demo, demo_with, ends_with, fill, first_space, newest_is_seen, nth, open,
    scroll_until, texts,
};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const PANE: &str = ".sd-message-pane";
const DIVIDER: &str = ".sd-new-divider";
const UNREAD: &str = ".sd-conversation-row.data-selected.data-unread";
const BAR: &str = ".sd-new-messages-bar";
const HOVER_BAR: &str = ".quick-reaction";

fn key(app: &App<'_>, key: impl Into<Key>) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

fn settle() {
    sleep(Duration::from_millis(600));
}

fn wheel(app: &mut App<'_>, lines: i32) {
    app.hover(PANE).unwrap();
    app.display.scroll(lines).unwrap();
    settle();
}

/// A message in the middle of the view, and where it is.
fn in_the_middle(app: &mut App<'_>) -> Node {
    let pane = app.wait_for(PANE);
    let words = app.find(WORDS).unwrap();
    let below_the_middle = |node: &Node| node.y > pane.y + pane.height / 2.0;
    words.into_iter().find(below_the_middle).unwrap()
}

/// It is where it was, and stays there.
#[track_caller]
fn has_not_moved(app: &mut App<'_>, held: &Node) {
    for _ in 0..4 {
        let words = app.find(WORDS).unwrap();
        let now = words.iter().find(|node| node.text == held.text);
        let now = now.map(|node| node.y);
        assert!(
            now.is_some_and(|y| (y - held.y).abs() < 1.5),
            "{:?} was at {} and is at {now:?}",
            held.text,
            held.y
        );
        sleep(Duration::from_millis(150));
    }
}

fn long_chat(display: &Display) -> App<'_> {
    let mut app = demo(display);
    open(&mut app, "Priya Castellan");
    fill(&mut app, "dm-priya", 60);
    newest_is_seen(&mut app, "filler 60");
    app
}

/// Opens Ines's chat at the first of so many new messages.
fn opened_at_the_new_ones(display: &Display, count: u32) -> App<'_> {
    let mut app = demo(display);
    fill(&mut app, "dm-ines", count);
    let newest = format!("filler {count}");
    app.wait_until(".sd-conversation-row .preview", |all| {
        texts(all).iter().any(|text| text.contains(&newest))
    });
    open(&mut app, "Ines Okafor");
    app.wait_for(DIVIDER);
    settle();
    app
}

#[test]
fn a_chat_stays_at_its_first_new_message() {
    // The later ones reach further back than what is loaded at first.
    for count in [45, 70] {
        let display = Display::start(1200, 800).unwrap();
        let mut app = opened_at_the_new_ones(&display, count);
        let held = in_the_middle(&mut app);
        // Something below grows, and older ones come in above.
        app.happens(&json!({
            "what": "edited", "chat": "dm-ines", "text": format!("filler {count}"),
            "to": "a\nmuch\nhigher\nmessage",
        }));
        has_not_moved(&mut app, &held);
        app.wait_for(DIVIDER);
        app.wait_for(UNREAD);
    }
}

#[test]
fn the_bar_counts_only_what_came_after_it_was_put_away() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = opened_at_the_new_ones(&display, 80);
    // Not so near the end that what arrives is shown at once.
    wheel(&mut app, 2);
    let says = |app: &mut App<'_>, count: &str| {
        app.wait_until(".sd-new-messages-bar .", |all| {
            texts(all).iter().any(|text| text.starts_with(count))
        });
    };
    says(&mut app, "8");
    let words = app.find(".sd-new-messages-bar .").unwrap();
    let read = words
        .iter()
        .find(|n| n.text.as_deref() == Some("Mark as read"));
    app.click_on(read.unwrap(), Button::Left).unwrap();
    app.wait_until(BAR, <[Node]>::is_empty);
    fill(&mut app, "dm-ines", 2);
    says(&mut app, "2 new messages");
}

#[test]
fn a_composer_that_grows_does_not_move_the_messages() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display);
    wheel(&mut app, -12);
    let held = in_the_middle(&mut app);
    app.click(COMPOSER).unwrap();
    let low = app.wait_for(COMPOSER).height;
    for _ in 0..5 {
        display.key(Key::ENTER, Modifiers::SHIFT).unwrap();
    }
    app.wait_until(COMPOSER, nth(0, |one| one.height > 3.0 * low));
    has_not_moved(&mut app, &held);
}

#[test]
fn what_changes_above_the_view_does_not_move_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display);
    wheel(&mut app, -3);
    let held = in_the_middle(&mut app);
    let number = held.text.as_ref().unwrap().rsplit(' ').next().unwrap();
    let number: u32 = number.parse().unwrap();
    // All of them are above the view, which holds fewer.
    let above = |back: u32| format!("filler {}", number - 18 - back);
    for what in [
        json!({"what": "reacted", "chat": "dm-priya", "text": above(2), "from": "priya", "emoji": "🎉"}),
        json!({"what": "edited", "chat": "dm-priya", "text": above(3), "to": "one\ntwo\nthree\nfour"}),
        json!({"what": "deleted", "chat": "dm-priya", "text": above(4)}),
    ] {
        app.happens(&what);
        has_not_moved(&mut app, &held);
    }
}

#[test]
fn older_messages_come_in_without_a_jump() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["long"]);
    first_space(&mut app);
    open(&mut app, "Orchard · Engineering");
    app.wait_until(WORDS, |all| all.len() > 5);
    app.happens(&json!({"what": "slow", "call": "history", "ms": 300}));
    app.hover(PANE).unwrap();
    // Each turn moves on by about the same, also when a page comes in.
    let mut last = in_the_middle(&mut app);
    let mut turns = 0;
    for _ in 0..40 {
        display.scroll(-6).unwrap();
        sleep(Duration::from_millis(180));
        let words = app.find(WORDS).unwrap();
        let now = words
            .iter()
            .find(|n| n.text == last.text && n.y > last.y - 5.0);
        if let Some(now) = now {
            let moved = now.y - last.y;
            assert!((-1.0..700.0).contains(&moved), "a jump of {moved} px");
            turns += 1;
        }
        last = words
            .into_iter()
            .find(|n| n.y > 90.0 && n.text.is_some())
            .unwrap();
    }
    assert!(turns > 20, "only {turns} turns could be followed");
}

/// Goes to a message that a search finds far back in the long chat.
fn far_back(app: &mut App<'_>) {
    first_space(app);
    open(app, "Orchard · Engineering");
    app.wait_until(WORDS, |all| all.len() > 5);
    app.display.key('f', Modifiers::CTRL).unwrap();
    app.wait_until(".chat-search .input", nth(0, |one| one.focused));
    app.display.type_text("quick recap").unwrap();
    app.wait_until(".chat-search .found-message", |all| all.len() == 1);
    key(app, Key::ENTER);
    app.wait_until(".message-row.data-current", nth(0, |one| one.focused));
    app.wait_until(WORDS, |all| {
        texts(all).iter().any(|t| t.starts_with("Quick recap"))
    });
    settle();
}

#[test]
fn from_far_back_the_way_down_leads_to_the_newest() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["long"]);
    first_space(&mut app);
    open(&mut app, "Orchard · Engineering");
    app.wait_until(WORDS, |all| all.len() > 5);
    settle();
    let newest = app.find(WORDS).unwrap().pop().unwrap().text.unwrap();
    far_back(&mut app);
    assert!(!ends_with(&newest)(&app.find(WORDS).unwrap()));
    app.hover(PANE).unwrap();
    scroll_until(&mut app, 60, WORDS, ends_with(&newest));
}

#[test]
fn a_message_sent_from_far_back_is_seen() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["long"]);
    far_back(&mut app);
    app.click(COMPOSER).unwrap();
    display.type_text("sent from far back").unwrap();
    key(&app, Key::ENTER);
    newest_is_seen(&mut app, "sent from far back");
}

#[test]
fn from_far_back_a_search_leads_to_another_message() {
    const FOUND: &str = ".chat-search .found-body .words";
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["long"]);
    far_back(&mut app);
    // The search is still beside the chat.
    app.click(".chat-search .input").unwrap();
    display.key('a', Modifiers::CTRL).unwrap();
    display.type_text("the").unwrap();
    app.wait_until(FOUND, |all| {
        all.len() > 3
            && texts(all)
                .iter()
                .all(|text| text.to_lowercase().contains("the"))
    });
    settle();
    let one = app.find(FOUND).unwrap().swap_remove(2);
    app.click_on(&one, Button::Left).unwrap();
    app.wait_until(".message-row.data-current", nth(0, |row| row.focused));
    settle();
    let row = app.wait_until(".message-row.data-current", nth(0, |row| row.focused));
    let words = app.find(WORDS).unwrap();
    let there = words
        .iter()
        .find(|text| (row[0].y..row[0].y + row[0].height).contains(&text.y));
    let says = there.unwrap().text.as_deref().unwrap();
    assert!(says.to_lowercase().contains("the"), "{says}");
}

#[test]
fn the_bar_is_on_the_message_that_comes_under_the_pointer() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display);
    let middle = in_the_middle(&mut app);
    app.hover_on(&middle).unwrap();
    app.wait_until(HOVER_BAR, |all| all.len() == 3);
    for lines in [-3, -3, -25, 28] {
        display.scroll(lines).unwrap();
        settle();
        let bars = app.wait_until(HOVER_BAR, |all| all.len() == 3);
        let apart = (bars[0].y - middle.y).abs();
        assert!(apart < 60.0, "the bar is {apart} px from the pointer");
    }
}

#[test]
fn a_message_is_followed_by_the_same_room_however_the_list_came_to_its_end() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = long_chat(&display);
    let mut rooms = vec![newest_is_seen(&mut app, "filler 60")];
    // With the wheel.
    wheel(&mut app, -8);
    wheel(&mut app, 20);
    rooms.push(newest_is_seen(&mut app, "filler 60"));
    // With the keys, and back to it.
    app.click(COMPOSER).unwrap();
    key(&app, Key::ESCAPE);
    app.wait_until(".message-row.data-current", nth(0, |one| one.focused));
    rooms.push(newest_is_seen(&mut app, "filler 60"));
    for _ in 0..30 {
        key(&app, Key::UP);
    }
    settle();
    for _ in 0..30 {
        key(&app, Key::DOWN);
    }
    rooms.push(newest_is_seen(&mut app, "filler 60"));
    // By a jump.
    wheel(&mut app, -40);
    app.click(".sd-jump-to-present").unwrap();
    rooms.push(newest_is_seen(&mut app, "filler 60"));
    // By sending one.
    app.click(COMPOSER).unwrap();
    display.type_text("sent").unwrap();
    key(&app, Key::ENTER);
    app.wait_until(".message-row.data-pending", <[Node]>::is_empty);
    rooms.push(newest_is_seen(&mut app, "sent"));
    for room in &rooms {
        assert!((room - rooms[0]).abs() <= 1.0, "{rooms:?}");
    }
}

#[test]
fn a_message_of_emoji_only_is_large() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    let mut height = |text: &str| {
        app.happens(&json!({"what": "message", "chat": "dm-priya", "text": text}));
        let words = app.wait_until(WORDS, ends_with(text));
        words.last().unwrap().height
    };
    let plain = height("a plain line");
    assert!((height("2024") - plain).abs() < 1.0);
    for large in ["😀🎉", "\u{2764}\u{fe0f}"] {
        assert!(height(large) > 1.8 * plain, "{large} is small");
    }
}
