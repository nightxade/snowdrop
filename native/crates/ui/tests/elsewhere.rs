//! What happens on the user's phone and at other people's while something is open here. Whatever
//! it was about closes with it, and the focus goes somewhere in the window.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, item, open, texts};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const COMPOSER: &str = ".sd-composer .composer-text";
const EDITOR: &str = ".message-editor .composer-text";
const WORDS: &str = ".sd-message-body .words";
const CURRENT: &str = ".message-row.data-current";
const TITLE: &str = ".modal-header .title";
const BAR: &str = ".request-bar";
const NOTICE: &str = ".group-notice";
const BUTTONS: &str = ".request-actions .button";

fn key(app: &App<'_>, key: impl Into<Key>) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

fn labelled(app: &mut App<'_>, selector: &str, label: &str) -> Node {
    let says = |node: &Node| node.text.as_deref() == Some(label);
    let all = app.wait_until(&format!("{selector} ."), |all| all.iter().any(says));
    all.into_iter().find(says).unwrap()
}

fn press(app: &mut App<'_>, selector: &str, label: &str) {
    let button = labelled(app, selector, label);
    app.click_on(&button, Button::Left).unwrap();
}

fn asked(app: &mut App<'_>) {
    app.wait_until(TITLE, |titles| !titles.is_empty());
}

fn closed(app: &mut App<'_>) {
    app.wait_until(TITLE, <[Node]>::is_empty);
}

fn told(app: &mut App<'_>, what: &str) {
    app.wait_until(".toast .title", |toasts| {
        texts(toasts).iter().any(|said| said.contains(what))
    });
}

/// The keyboard still has somewhere to go on from.
fn focus_is_somewhere(app: &mut App<'_>) {
    app.wait_until(".", |all| all.iter().any(|node| node.focused));
}

fn write(app: &mut App<'_>, text: &str) {
    app.click(COMPOSER).unwrap();
    app.display.type_text(text).unwrap();
}

/// Sends it and waits for it.
fn send(app: &mut App<'_>, text: &str) {
    write(app, text);
    key(app, Key::ENTER);
    app.wait_until(WORDS, |all| texts(all).last() == Some(&text));
    app.wait_until(COMPOSER, |all| all.len() == 1);
}

/// A message of theirs, with its menu open.
fn menu_of_theirs(app: &mut App<'_>, chat: &str, text: &str) {
    app.happens(&json!({"what": "message", "chat": chat, "text": text}));
    let all = app.wait_until(WORDS, |all| texts(all).last() == Some(&text));
    app.click_on(all.last().unwrap(), Button::Right).unwrap();
}

fn answer(app: &mut App<'_>, chat: &str, answer: &str) {
    app.happens(&json!({"what": "answered", "chat": chat, "answer": answer}));
}

fn blocked(app: &mut App<'_>) {
    app.wait_until(COMPOSER, <[Node]>::is_empty);
    labelled(app, BUTTONS, "Unblock");
}

// A request

const REQUEST: &str = "request-dm";

fn request(display: &Display) -> App<'_> {
    let mut app = demo(display);
    open(&mut app, "Marlowe Quist");
    app.wait_for(BAR);
    app
}

fn focus_on(app: &mut App<'_>, label: &str) {
    common::tab_to(app, BUTTONS, |all| all.iter().any(|b| b.focused));
    for _ in 0..4 {
        let on = app.find(BUTTONS).unwrap().into_iter().find(|b| b.focused);
        let says = labelled(app, BUTTONS, label);
        if on.is_some_and(|b| b.x <= says.x && says.x < b.x + b.width) {
            return;
        }
        key(app, Key::TAB);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("{label} does not get the focus");
}

#[test]
fn a_question_about_a_request_goes_when_the_phone_accepts_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = request(&display);
    press(&mut app, BUTTONS, "Delete");
    asked(&mut app);
    answer(&mut app, REQUEST, "accept");
    closed(&mut app);
    app.wait_for(COMPOSER);
    focus_is_somewhere(&mut app);
}

#[test]
fn the_phone_accepts_a_request_under_the_focused_button() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = request(&display);
    focus_on(&mut app, "Accept");
    answer(&mut app, REQUEST, "accept");
    app.wait_until(BAR, <[Node]>::is_empty);
    focus_is_somewhere(&mut app);
}

#[test]
fn the_phone_blocks_a_request_under_the_focused_button() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = request(&display);
    focus_on(&mut app, "Block");
    answer(&mut app, REQUEST, "block");
    labelled(&mut app, BUTTONS, "Unblock");
    focus_is_somewhere(&mut app);
}

/// The row below the open one has the focus, with the open one gone.
fn focus_is_beside(app: &mut App<'_>, beside: &str) {
    app.wait_until(BAR, <[Node]>::is_empty);
    app.wait_until(".sd-conversation-row .title", |titles| {
        !texts(titles).contains(&"Marlowe Quist")
    });
    let row = common::row(app, beside);
    app.wait_until(".chat-row", |all| {
        let on = all.iter().find(|node| node.focused);
        on.is_some_and(|on| row.y <= on.y + 1.0 && on.y < row.y + row.height)
    });
}

fn below_the_request(app: &mut App<'_>) -> String {
    let titles = app.find(".sd-conversation-row .title").unwrap();
    let titles = texts(&titles);
    let at = titles.iter().position(|t| *t == "Marlowe Quist").unwrap();
    titles[at + 1].to_owned()
}

#[test]
fn a_deleted_request_leaves_the_focus_on_the_row_beside_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = request(&display);
    let beside = below_the_request(&mut app);
    press(&mut app, BUTTONS, "Delete");
    asked(&mut app);
    press(&mut app, ".modal-footer .button", "Delete");
    closed(&mut app);
    focus_is_beside(&mut app, &beside);
}

#[test]
fn a_request_deleted_on_the_phone_leaves_the_focus_on_the_row_beside_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = request(&display);
    let beside = below_the_request(&mut app);
    focus_on(&mut app, "Accept");
    answer(&mut app, REQUEST, "delete");
    focus_is_beside(&mut app, &beside);
}

// The place to write

#[test]
fn a_group_becomes_admins_only_while_the_user_writes() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Allotment Plot 14");
    write(&mut app, "half a thought");
    app.happens(&json!({
        "what": "admin", "chat": "allotment", "who": "me", "is_admin": false
    }));
    app.happens(&json!({"what": "admins_only", "chat": "allotment"}));
    app.wait_until(COMPOSER, <[Node]>::is_empty);
    app.wait_for(NOTICE);
    focus_is_somewhere(&mut app);
}

#[test]
fn the_user_leaves_a_group_on_the_phone_while_writing_here() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Allotment Plot 14");
    write(&mut app, "half a thought");
    app.happens(&json!({"what": "left", "chat": "allotment"}));
    app.wait_until(COMPOSER, <[Node]>::is_empty);
    app.wait_for(NOTICE);
    focus_is_somewhere(&mut app);
}

#[test]
fn someone_is_blocked_on_the_phone_while_the_user_writes_to_them() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    write(&mut app, "half a thought");
    answer(&mut app, "dm-priya", "block");
    blocked(&mut app);
    focus_is_somewhere(&mut app);
}

#[test]
fn the_stickers_go_when_the_chat_is_blocked_on_the_phone() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    app.click(".composer-stickers").unwrap();
    app.wait_until(".sticker-cell", |all| all.iter().any(|n| n.focused));
    answer(&mut app, "dm-priya", "block");
    app.wait_until(".sticker-cell", <[Node]>::is_empty);
    blocked(&mut app);
    focus_is_somewhere(&mut app);
}

// A message

#[test]
fn an_edit_goes_when_the_chat_is_blocked_on_the_phone() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    send(&mut app, "to be edited");
    key(&app, Key::UP);
    app.wait_until(EDITOR, |all| all.iter().any(|n| n.focused));
    app.display.type_text(" more").unwrap();
    answer(&mut app, "dm-priya", "block");
    app.wait_until(EDITOR, <[Node]>::is_empty);
    focus_is_somewhere(&mut app);
}

#[test]
fn a_deletion_for_everyone_is_not_asked_about_in_a_blocked_chat() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    send(&mut app, "to be deleted");
    key(&app, Key::ESCAPE);
    app.wait_until(CURRENT, |all| all.iter().any(|n| n.focused));
    key(&app, Key::DELETE);
    asked(&mut app);
    answer(&mut app, "dm-priya", "block");
    closed(&mut app);
    focus_is_somewhere(&mut app);
}

#[test]
fn the_reactions_go_when_the_chat_is_blocked_and_do_not_come_back() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    send(&mut app, "to be reacted to");
    key(&app, Key::ESCAPE);
    app.wait_until(CURRENT, |all| all.iter().any(|n| n.focused));
    key(&app, '+');
    app.wait_until(".emoji-search", |all| !all.is_empty());
    answer(&mut app, "dm-priya", "block");
    app.wait_until(".emoji-search", <[Node]>::is_empty);
    focus_is_somewhere(&mut app);
    answer(&mut app, "dm-priya", "unblock");
    app.wait_for(COMPOSER);
    assert!(app.find(".emoji-search").unwrap().is_empty());
}

#[test]
fn dialogs_about_a_message_go_when_it_is_deleted_for_everyone() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    for (text, entry) in [
        ("to be looked at", "Message details"),
        ("to be forwarded", "Forward"),
    ] {
        menu_of_theirs(&mut app, "dm-priya", text);
        let entry = item(&mut app, entry);
        app.click_on(&entry, Button::Left).unwrap();
        app.wait_until(".modal", |all| !all.is_empty());
        app.happens(&json!({"what": "deleted", "chat": "dm-priya", "text": text}));
        app.wait_until(".modal", <[Node]>::is_empty);
        focus_is_somewhere(&mut app);
    }
}

#[test]
fn a_deletion_for_everyone_is_not_asked_about_once_it_is_done() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    send(&mut app, "to be deleted");
    key(&app, Key::ESCAPE);
    app.wait_until(CURRENT, |all| all.iter().any(|n| n.focused));
    key(&app, Key::DELETE);
    asked(&mut app);
    app.happens(&json!({"what": "deleted", "chat": "dm-priya", "text": "to be deleted"}));
    closed(&mut app);
    focus_is_somewhere(&mut app);
}

#[test]
fn a_group_the_user_left_offers_nothing_that_is_sent() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Allotment Plot 14");
    app.happens(&json!({"what": "message", "chat": "allotment", "text": "read only now"}));
    app.happens(&json!({"what": "left", "chat": "allotment"}));
    app.wait_until(COMPOSER, <[Node]>::is_empty);
    let all = app.wait_until(WORDS, |all| texts(all).last() == Some(&"read only now"));
    app.click_on(all.last().unwrap(), Button::Right).unwrap();
    item(&mut app, "Copy text");
    let entries = app.find(".menu-item .text").unwrap();
    let entries = texts(&entries);
    assert!(entries.contains(&"Delete for me"));
    for gone in [
        "Add reaction",
        "Pin message",
        "Reply",
        "Edit message",
        "Delete for everyone",
    ] {
        assert!(!entries.contains(&gone), "{gone} in {entries:?}");
    }
}

#[test]
fn nothing_is_forwarded_to_a_group_left_after_it_was_picked() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    menu_of_theirs(&mut app, "dm-priya", "into a group");
    let entry = item(&mut app, "Forward");
    app.click_on(&entry, Button::Left).unwrap();
    app.wait_until(".palette-input", |all| all.iter().any(|n| n.focused));
    app.display.type_text("allotment").unwrap();
    app.wait_until(".palette-item", |all| all.len() == 1);
    key(&app, Key::ENTER);
    app.wait_until(".palette-item.data-checked", |all| all.len() == 1);
    app.happens(&json!({"what": "left", "chat": "allotment"}));
    app.display.key(Key::ENTER, Modifiers::CTRL).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    app.display.key(Key::ENTER, Modifiers::CTRL).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    if !app.find(".modal").unwrap().is_empty() {
        key(&app, Key::ESCAPE);
        key(&app, Key::ESCAPE);
        app.wait_until(".modal", <[Node]>::is_empty);
    }
    open(&mut app, "Allotment Plot 14");
    let there = app.wait_until(WORDS, |all| !all.is_empty());
    assert!(!texts(&there).contains(&"into a group"));
}

// A group

fn about(app: &mut App<'_>, label: &str) {
    app.click(".chat-title").unwrap();
    press(app, ".about-chat .button", label);
    asked(app);
}

#[test]
fn leaving_is_not_asked_about_once_the_user_left_on_the_phone() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Allotment Plot 14");
    about(&mut app, "Leave group");
    app.happens(&json!({"what": "left", "chat": "allotment"}));
    closed(&mut app);
    told(&mut app, "no longer in this group");
    focus_is_somewhere(&mut app);
}

const MEMBER: &str = ".members .member-name";

/// The user runs the allotment.
fn allotment(display: &Display) -> App<'_> {
    let mut app = demo(display);
    open(&mut app, "Allotment Plot 14");
    app.happens(&json!({"what": "admin", "chat": "allotment", "who": "me", "is_admin": true}));
    app
}

fn member(app: &mut App<'_>, name: &str) -> Node {
    let is = |node: &Node| node.text.as_deref() == Some(name);
    let all = app.wait_until(MEMBER, |all| all.iter().any(is));
    all.into_iter().find(is).unwrap()
}

#[test]
fn a_profile_stays_open_when_its_member_becomes_an_admin() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = allotment(&display);
    let who = member(&mut app, "Jonah Pell");
    app.click_on(&who, Button::Left).unwrap();
    app.wait_for(".profile-name");
    app.happens(&json!({"what": "admin", "chat": "allotment", "who": "jonah", "is_admin": true}));
    let before = who.y;
    app.wait_until(MEMBER, |all| {
        let jonah = all.iter().find(|n| n.text.as_deref() == Some("Jonah Pell"));
        jonah.is_some_and(|n| (n.y - before).abs() > 1.0)
    });
    let name = app.wait_for(".profile-name");
    assert_eq!(name.text.as_deref(), Some("Jonah Pell"));
}

#[test]
fn a_member_who_was_removed_is_not_asked_about() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = allotment(&display);
    let who = member(&mut app, "Jonah Pell");
    app.click_on(&who, Button::Right).unwrap();
    let entry = item(&mut app, "Make admin");
    app.click_on(&entry, Button::Left).unwrap();
    asked(&mut app);
    app.happens(&json!({"what": "removed", "chat": "allotment", "who": "jonah"}));
    closed(&mut app);
    focus_is_somewhere(&mut app);
}
