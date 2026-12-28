//! Where the keyboard is: after going to a chat, when what it was on is taken away by somebody
//! else, and when a list or a bar it was in closes.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::thread::sleep;
use std::time::Duration;

use common::{
    COMPOSER, CURRENT, EDITOR, PENDING, WORDS, demo, demo_with, ends_with, fill, focused,
    has_focus, item, key, nth, open, row, texts,
};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const FIELD: &str = ".chat-search .input";
const FOUND: &str = ".chat-search .found-message";
const FOUND_WORDS: &str = ".chat-search .found-body .words";
const MEMBER: &str = ".members .member";
const TOAST: &str = ".toast";

/// It has the focus, and nothing takes it away again.
#[track_caller]
fn keeps_focus(app: &mut App<'_>, selector: &str) {
    has_focus(app, selector);
    sleep(Duration::from_millis(500));
    assert!(focused(&app.find(selector).unwrap()), "{selector} lost it");
}

fn arrives(app: &mut App<'_>, text: &str) {
    app.happens(&json!({"what": "message", "chat": "dm-priya", "text": text}));
    app.wait_until(WORDS, ends_with(text));
}

/// Opens Priya's chat, where these have just arrived.
fn chat_with<'a>(display: &'a Display, all: &[&str]) -> App<'a> {
    let mut app = demo(display);
    open(&mut app, "Priya Castellan");
    app.click(COMPOSER).unwrap();
    has_focus(&mut app, COMPOSER);
    for text in all {
        arrives(&mut app, text);
    }
    app
}

fn said(app: &mut App<'_>, text: &str) -> Node {
    let is_it = |node: &Node| node.text.as_deref() == Some(text);
    let all = app.wait_until(WORDS, |all| all.iter().any(is_it));
    all.into_iter().find(is_it).unwrap()
}

/// Clicks a message, which has the focus then.
fn stand_on(app: &mut App<'_>, text: &str) {
    let words = said(app, text);
    app.click_on(&words, Button::Left).unwrap();
    is_on(app, text);
}

/// The message with the focus is this one.
#[track_caller]
fn is_on(app: &mut App<'_>, text: &str) {
    let started = std::time::Instant::now();
    loop {
        // Looked up each time: the list may still move.
        let words = said(app, text);
        let rows = app.find(CURRENT).unwrap();
        let holds = |row: &Node| words.y >= row.y - 1.0 && words.y < row.y + row.height + 1.0;
        if rows.iter().any(|row| row.focused && holds(row)) {
            return;
        }
        assert!(
            started.elapsed().as_secs() < 5,
            "{text:?} has no focus: {rows:?}"
        );
        sleep(Duration::from_millis(20));
    }
}

fn search(app: &mut App<'_>, text: &str, found: usize) {
    app.display.key('f', Modifiers::CTRL).unwrap();
    has_focus(app, FIELD);
    app.display.type_text(text).unwrap();
    app.wait_until(FOUND_WORDS, |all| all.len() == found);
}

fn no_search(app: &mut App<'_>) {
    app.wait_until(".chat-search", <[Node]>::is_empty);
    keeps_focus(app, COMPOSER);
}

#[test]
fn an_answer_and_an_edit_from_the_keyboard() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &["their message"]);
    display.type_text("a first message").unwrap();
    key(&app, Key::ENTER);
    app.wait_until(WORDS, ends_with("a first message"));
    key(&app, Key::ESCAPE);
    is_on(&mut app, "a first message");
    key(&app, Key::UP);
    is_on(&mut app, "their message");
    key(&app, 'r');
    app.wait_for(".sd-reply-bar");
    has_focus(&mut app, COMPOSER);
    let quotes = app.find(".message-row .quote").unwrap().len();
    display.type_text("this is the answer").unwrap();
    key(&app, Key::ENTER);
    app.wait_until(WORDS, ends_with("this is the answer"));
    app.wait_until(PENDING, <[Node]>::is_empty);
    app.wait_until(".message-row .quote", |all| all.len() == quotes + 1);
    has_focus(&mut app, COMPOSER);
    key(&app, Key::UP);
    has_focus(&mut app, EDITOR);
    display.type_text(" (edited)").unwrap();
    key(&app, Key::ENTER);
    app.wait_until(WORDS, |all| {
        texts(all)
            .last()
            .unwrap()
            .starts_with("this is the answer (edited)")
    });
}

#[test]
fn escape_right_after_sending_stays_on_the_message() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &[]);
    app.happens(&json!({"what": "slow", "call": "send", "ms": 800}));
    display.type_text("sent in a hurry").unwrap();
    key(&app, Key::ENTER);
    app.wait_until(PENDING, |rows| rows.len() == 1);
    key(&app, Key::ESCAPE);
    is_on(&mut app, "sent in a hurry");
    app.wait_until(PENDING, <[Node]>::is_empty);
    sleep(Duration::from_millis(500));
    is_on(&mut app, "sent in a hurry");
}

/// Out of the composer, with Vim's keys in it or not.
fn escape_goes_back(display: &Display, with: &[&str], escapes: usize) {
    const REPLY: &str = ".sd-reply-bar";
    let mut app = demo_with(display, with);
    open(&mut app, "Priya Castellan");
    for text in ["one", "two", "three"] {
        arrives(&mut app, text);
    }
    let leave = |app: &App<'_>| {
        for _ in 0..escapes {
            key(app, Key::ESCAPE);
        }
    };
    let answers = |app: &mut App<'_>| {
        display.type_text("r").unwrap();
        app.wait_until(REPLY, |bars| bars.len() == 1);
        has_focus(app, COMPOSER);
    };
    stand_on(&mut app, "one");
    answers(&mut app);
    leave(&app);
    app.wait_until(REPLY, <[Node]>::is_empty);
    is_on(&mut app, "one");
    answers(&mut app);
    display.type_text("half typed").unwrap();
    app.wait_until(COMPOSER, |field| texts(field) == ["half typed"]);
    leave(&app);
    is_on(&mut app, "one");
    assert_eq!(app.find(REPLY).unwrap().len(), 1);
    key(&app, Key::ESCAPE);
    app.wait_until(REPLY, <[Node]>::is_empty);
    is_on(&mut app, "one");
    // With no answer it is the newest, not where the user came from.
    app.click(COMPOSER).unwrap();
    has_focus(&mut app, COMPOSER);
    leave(&app);
    is_on(&mut app, "three");
    app.wait_until(COMPOSER, |field| texts(field) == ["half typed"]);
}

#[test]
fn escape_goes_back_to_what_is_answered_and_else_to_the_newest_message() {
    let display = Display::start(1200, 800).unwrap();
    escape_goes_back(&display, &[], 1);
}

#[test]
fn escape_goes_to_the_same_messages_with_vim_mode_on() {
    let display = Display::start(1200, 800).unwrap();
    escape_goes_back(&display, &["vim", "vim-keys-only"], 1);
}

#[test]
fn escape_goes_to_the_same_messages_from_vims_normal_mode() {
    let display = Display::start(1200, 800).unwrap();
    escape_goes_back(&display, &["vim"], 2);
}

/// Goes on from the composer, with the keys, to a chat that was never open.
fn goes_to_a_new_chat(app: &mut App<'_>, wait: Duration) {
    app.display.key(Key::DOWN, Modifiers::ALT).unwrap();
    app.wait_until(".chat-title-text", |all| texts(all) != ["Priya Castellan"]);
    sleep(wait);
    app.wait_until(WORDS, |all| !all.is_empty());
    keeps_focus(app, CURRENT);
    app.display.key('k', Modifiers::CTRL).unwrap();
    has_focus(app, ".palette-input");
    app.display.type_text("raff").unwrap();
    app.wait_until(".palette-item .title", |all| {
        texts(all).first() == Some(&"Rafferty Obi")
    });
    key(app, Key::ENTER);
    app.wait_until(".chat-title-text", |all| texts(all) == ["Rafferty Obi"]);
    sleep(wait);
    app.wait_until(WORDS, |all| !all.is_empty());
    keeps_focus(app, CURRENT);
}

#[test]
fn a_new_chat_takes_the_focus_to_its_messages() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &[]);
    goes_to_a_new_chat(&mut app, Duration::ZERO);
}

#[test]
fn a_new_chat_does_so_too_when_its_messages_come_late() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &[]);
    app.happens(&json!({"what": "slow", "call": "history", "ms": 1500}));
    goes_to_a_new_chat(&mut app, Duration::from_millis(1600));
}

#[test]
fn page_up_stays_on_the_messages() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &[]);
    fill(&mut app, "dm-priya", 80);
    app.wait_until(WORDS, ends_with("filler 80"));
    key(&app, Key::ESCAPE);
    is_on(&mut app, "filler 80");
    for _ in 0..3 {
        let before = app.find(WORDS).unwrap();
        key(&app, Key::PAGE_UP);
        app.wait_until(WORDS, |all| texts(all) != texts(&before));
        keeps_focus(&mut app, CURRENT);
    }
    key(&app, Key::UP);
    keeps_focus(&mut app, CURRENT);
}

#[test]
fn the_reaction_picker_gives_the_message_back() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &["react to me"]);
    key(&app, Key::ESCAPE);
    is_on(&mut app, "react to me");
    key(&app, '+');
    app.wait_for(".emoji-picker");
    key(&app, Key::ESCAPE);
    app.wait_until(".emoji-picker", <[Node]>::is_empty);
    is_on(&mut app, "react to me");
}

#[test]
fn a_search_ends_in_the_composer_however_it_is_closed() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &["needle in the haystack"]);
    search(&mut app, "needle", 1);
    display.key('f', Modifiers::CTRL).unwrap();
    no_search(&mut app);
    // One Escape, with text in the field.
    search(&mut app, "needle", 1);
    key(&app, Key::ESCAPE);
    no_search(&mut app);
    // From what was found.
    search(&mut app, "needle", 1);
    key(&app, Key::DOWN);
    has_focus(&mut app, FOUND);
    key(&app, Key::ESCAPE);
    no_search(&mut app);
    // From the message that was gone to.
    search(&mut app, "needle", 1);
    key(&app, Key::ENTER);
    is_on(&mut app, "needle in the haystack");
    key(&app, Key::ESCAPE);
    no_search(&mut app);
    // With its own button.
    search(&mut app, "needle", 1);
    let close = app.find(".chat-search-head .icon-button").unwrap().pop();
    app.click_on(&close.unwrap(), Button::Left).unwrap();
    no_search(&mut app);
    // A long word without a space stays in the panel.
    let long = format!("https://example.test/{}", "a".repeat(130));
    display.key('f', Modifiers::CTRL).unwrap();
    has_focus(&mut app, FIELD);
    display.type_text(&long).unwrap();
    let said = app.wait_until(".chat-search .", |all| {
        texts(all)
            .iter()
            .any(|text| text.starts_with("No messages match"))
    });
    let panel = app.wait_for(".chat-search");
    for part in said {
        let in_field = part.kind == "GtkText";
        let fits = part.x + part.width <= panel.x + panel.width + 1.0;
        assert!(in_field || fits, "{part:?} is wider than {panel:?}");
    }
}

#[test]
fn what_was_found_goes_when_it_is_deleted() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &["needle first", "needle second"]);
    search(&mut app, "needle", 2);
    key(&app, Key::DOWN);
    app.wait_until(FOUND, nth(0, |one| one.focused));
    key(&app, Key::DOWN);
    app.wait_until(FOUND, nth(1, |one| one.focused));
    app.happens(&json!({"what": "deleted", "chat": "dm-priya", "text": "needle first"}));
    app.wait_until(FOUND_WORDS, |all| texts(all) == ["needle second"]);
    keeps_focus(&mut app, ".chat-search .");
}

#[test]
fn a_message_that_goes_leaves_the_focus_to_the_next() {
    let display = Display::start(1200, 800).unwrap();
    let all = ["first of three", "second of three", "third of three"];
    let mut app = chat_with(&display, &all);
    stand_on(&mut app, all[1]);
    let gone = |app: &mut App<'_>, text: &str| {
        app.happens(&json!({"what": "deleted_for_me", "chat": "dm-priya", "text": text}));
        app.wait_until(WORDS, |all| !texts(all).contains(&text));
    };
    gone(&mut app, all[1]);
    is_on(&mut app, all[2]);
    gone(&mut app, all[2]);
    is_on(&mut app, all[0]);
}

#[test]
fn a_message_that_is_deleted_around_the_focus_keeps_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &["about to be deleted", "a later message"]);
    stand_on(&mut app, "about to be deleted");
    common::enter_message(&mut app);
    app.happens(&json!({"what": "deleted", "chat": "dm-priya", "text": "about to be deleted"}));
    app.wait_until(WORDS, |all| !texts(all).contains(&"about to be deleted"));
    keeps_focus(&mut app, CURRENT);
}

/// Opens and closes the card of a member, whose row has the focus then.
fn stand_on_member(app: &mut App<'_>, at: usize) {
    let rows = app.find(MEMBER).unwrap();
    app.click_on(&rows[at], Button::Left).unwrap();
    app.wait_for(".profile");
    key(app, Key::ESCAPE);
    app.wait_until(".profile", <[Node]>::is_empty);
    app.wait_until(MEMBER, nth(at, |one| one.focused));
}

#[test]
fn a_member_that_goes_leaves_the_focus_to_the_next() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Allotment Plot 14");
    let names = ".members .member-name";
    let all = app.wait_until(names, |all| all.len() >= 4);
    let goes = |app: &mut App<'_>, name: &str, key: &str| {
        let shown = app.find(names).unwrap();
        let at = texts(&shown)
            .iter()
            .position(|n| n.starts_with(name))
            .unwrap();
        stand_on_member(app, at);
        app.happens(&json!({"what": "removed", "chat": "allotment", "who": key}));
        app.wait_until(MEMBER, |rows| rows.len() == shown.len() - 1);
        // The last one leaves it to the one before.
        let heir = at.min(shown.len() - 2);
        app.wait_until(MEMBER, nth(heir, |one| one.focused));
    };
    goes(&mut app, "Jonah", "jonah");
    goes(&mut app, "Rosalind", "mum");
    assert_eq!(app.find(names).unwrap().len(), all.len() - 2);
    keeps_focus(&mut app, MEMBER);
    // The panel closes around it.
    display
        .key('M', Modifiers::CTRL | Modifiers::SHIFT)
        .unwrap();
    app.wait_until(".members", <[Node]>::is_empty);
    keeps_focus(&mut app, ".sd-member-toggle");
}

#[test]
fn a_pinned_message_that_is_deleted_leaves_the_list_of_pins() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &["pinned and then deleted"]);
    let words = said(&mut app, "pinned and then deleted");
    app.click_on(&words, Button::Right).unwrap();
    let pin = item(&mut app, "Pin message");
    app.click_on(&pin, Button::Left).unwrap();
    app.wait_until(".modal-footer .button", focused);
    key(&app, Key::ENTER);
    app.wait_until(".modal", <[Node]>::is_empty);
    app.click(".sd-pins").unwrap();
    let pinned = ".found-message .words";
    app.wait_until(pinned, |all| {
        texts(all).contains(&"pinned and then deleted")
    });
    app.happens(&json!({
        "what": "deleted", "chat": "dm-priya", "text": "pinned and then deleted",
    }));
    app.wait_until(pinned, |all| {
        !texts(all).contains(&"pinned and then deleted")
    });
}

/// Two toasts, as archiving one chat and marking another as unread give.
fn two_toasts(app: &mut App<'_>) {
    for (chat, entry) in [
        ("Bram Hale", "Archive"),
        ("Oren Blackwood", "Mark as unread"),
    ] {
        let chat = row(app, chat);
        app.click_on(&chat, Button::Right).unwrap();
        let entry = item(app, entry);
        app.click_on(&entry, Button::Left).unwrap();
        app.wait_until(".menu-list", <[Node]>::is_empty);
    }
    app.wait_until(TOAST, |all| all.len() == 2);
}

#[test]
fn the_toasts_are_gone_to_and_left_with_the_keys() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &[]);
    two_toasts(&mut app);
    app.click(COMPOSER).unwrap();
    has_focus(&mut app, COMPOSER);
    display.key('t', Modifiers::ALT).unwrap();
    has_focus(&mut app, TOAST);
    key(&app, Key::ESCAPE);
    keeps_focus(&mut app, COMPOSER);
    // A dialog that is opened from there has the keyboard.
    display.key('t', Modifiers::ALT).unwrap();
    has_focus(&mut app, TOAST);
    display.key('k', Modifiers::CTRL).unwrap();
    keeps_focus(&mut app, ".palette-input");
}

#[test]
fn a_connection_that_is_back_leaves_the_focus_in_the_window() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &[]);
    app.happens(&json!({"what": "connection", "status": "offline"}));
    app.wait_for(".banner.trouble .banner-act");
    app.click(".banner.trouble .banner-act").unwrap();
    app.wait_until(".banner.trouble", <[Node]>::is_empty);
    keeps_focus(&mut app, ".");
}

#[test]
fn a_quick_reaction_leaves_the_focus_where_it_was() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &["react to me"]);
    let words = said(&mut app, "react to me");
    let before = app.find(".reaction").unwrap().len();
    for now in [before + 1, before] {
        app.hover_on(&words).unwrap();
        let quick = app.wait_until(".quick-reaction", |quick| quick.len() == 3);
        app.click_on(&quick[0], Button::Left).unwrap();
        // The same one again takes it back.
        app.wait_until(".reaction", |all| all.len() == now);
        app.hover(".sd-sidebar").unwrap();
        keeps_focus(&mut app, COMPOSER);
    }
}

#[test]
fn the_menu_has_three_keys() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &["about this"]);
    stand_on(&mut app, "about this");
    for (pressed, held) in [
        (Key::F10, Modifiers::SHIFT),
        (Key::MENU, Modifiers::NONE),
        (Key::ENTER, Modifiers::CTRL),
    ] {
        display.key(pressed, held).unwrap();
        has_focus(&mut app, ".menu-item");
        key(&app, Key::ESCAPE);
        app.wait_until(".menu-list", <[Node]>::is_empty);
        is_on(&mut app, "about this");
    }
}

#[test]
fn a_message_is_found_by_who_it_names() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &[]);
    app.happens(&json!({
        "what": "message", "chat": "dm-priya", "text": "hey \u{fffc} about lunchtime",
        "mentions": "me",
    }));
    app.wait_until(WORDS, |all| {
        texts(all)
            .last()
            .is_some_and(|text| text.contains("about lunchtime"))
    });
    search(&mut app, "lunchtime", 1);
    display.key('a', Modifiers::CTRL).unwrap();
    display.type_text("Juniper").unwrap();
    app.wait_until(FIELD, |field| texts(field) == ["Juniper"]);
    sleep(Duration::from_millis(500));
    app.wait_until(FOUND_WORDS, |all| {
        all.len() == 1 && texts(all)[0].contains("about lunchtime")
    });
}

/// A toast goes once its action is used, as the one about a pinned chat that was archived.
#[test]
fn a_toast_that_goes_hands_the_focus_on() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = chat_with(&display, &[]);
    let choose = |app: &mut App<'_>, chat: &str, entry: &str| {
        let chat = row(app, chat);
        app.click_on(&chat, Button::Right).unwrap();
        let entry = item(app, entry);
        app.click_on(&entry, Button::Left).unwrap();
        app.wait_until(".menu-list", <[Node]>::is_empty);
    };
    // The keyboard comes to the newest, and the one with the action is that or comes before it.
    let undo = |app: &mut App<'_>, way: Modifiers| {
        app.wait_for(".toast .action");
        app.click(COMPOSER).unwrap();
        has_focus(app, COMPOSER);
        display.key('t', Modifiers::ALT).unwrap();
        has_focus(app, TOAST);
        display.key(Key::TAB, way).unwrap();
        has_focus(app, ".toast .action");
        display.key(Key::ENTER, Modifiers::NONE).unwrap();
        app.wait_until(".toast .action", <[Node]>::is_empty);
    };
    choose(&mut app, "Lucía Fenwick", "Archive");
    undo(&mut app, Modifiers::NONE);
    keeps_focus(&mut app, COMPOSER);
    choose(&mut app, "Lucía Fenwick", "Archive");
    choose(&mut app, "Oren Blackwood", "Mark as unread");
    app.wait_until(TOAST, |all| all.len() == 2);
    undo(&mut app, Modifiers::SHIFT);
    keeps_focus(&mut app, TOAST);
}

#[test]
fn the_next_space_takes_the_focus_of_a_row_along() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = common::demo_with(&display, &["keys"]);
    open(&mut app, "Priya Castellan");
    has_focus(&mut app, ".sd-sidebar .chat-row");
    display.key('n', Modifiers::ALT).unwrap();
    app.wait_for(".space-name");
    keeps_focus(&mut app, ".");
}

#[test]
fn the_toasts_are_left_for_somewhere_when_nothing_had_the_focus() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    app.happens(&json!({"notice": "something happened"}));
    app.wait_for(TOAST);
    assert!(!app.find(".").unwrap().iter().any(|node| node.focused));
    display.key('t', Modifiers::ALT).unwrap();
    has_focus(&mut app, TOAST);
    key(&app, Key::ESCAPE);
    app.wait_until(TOAST, |all| all.iter().all(|toast| !toast.focused));
    keeps_focus(&mut app, ".");
}
