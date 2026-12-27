//! The top of the chat on the demo account, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, first_space, item, nth, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TITLE: &str = ".chat-title-text";
const PINS: &str = ".sd-pins";
const FOUND: &str = ".found-message";
const ABOUT: &str = ".about-chat";
const WORDS: &str = ".sd-message-body .words";

fn says(app: &mut App<'_>, selector: &str, what: &[&str]) {
    app.wait_until(selector, |nodes| texts(nodes) == what);
}

fn gone(app: &mut App<'_>, selector: &str) {
    app.wait_until(selector, <[Node]>::is_empty);
}

#[test]
fn it_says_which_chat_is_open() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    assert!(app.find(".chat-header").unwrap().is_empty());
    open(&mut app, "Lucía Fenwick");
    says(&mut app, TITLE, &["Lucía Fenwick"]);
    picture(&mut app, "header.png");
    open(&mut app, "Annika Moreau");
    says(&mut app, TITLE, &["Annika Moreau"]);
}

#[test]
fn a_chat_is_told_about() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Book Nook");
    app.click(".chat-title").unwrap();
    says(&mut app, ".about-title", &["Book Nook"]);
    // The keyboard begins with the first of them.
    app.wait_until(".about-chat .button", nth(0, |one| one.focused));
    picture(&mut app, "about-group.png");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    gone(&mut app, ABOUT);

    open(&mut app, "Lucía Fenwick");
    app.click(".chat-title").unwrap();
    says(&mut app, ".about-title", &["Lucía Fenwick"]);
    picture(&mut app, "about-person.png");
    // What it opens takes its place.
    let block = app.find(".about-buttons .button.danger").unwrap();
    app.click_on(&block[0], Button::Left).unwrap();
    gone(&mut app, ABOUT);
    let title = app.wait_for(".modal .title");
    assert_eq!(title.text.as_deref(), Some("Block Lucía Fenwick?"));
}

#[test]
fn a_pin_is_listed_and_leads_to_its_message() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Ines Okafor");
    let words = app.wait_until(WORDS, |all| all.len() > 5).pop().unwrap();
    app.click(PINS).unwrap();
    app.wait_until(".found-nothing-title", |all| {
        texts(all) == ["Nothing pinned yet"]
    });
    picture(&mut app, "pins-none.png");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    gone(&mut app, ".found");

    app.click_on(&words, Button::Right).unwrap();
    let pin = item(&mut app, "Pin message");
    app.click_on(&pin, Button::Left).unwrap();
    app.wait_for(".modal .excerpt");
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    gone(&mut app, ".modal");
    app.click(PINS).unwrap();
    app.wait_until(FOUND, |found| found.len() == 1 && found[0].focused);
    picture(&mut app, "pins.png");
    // Chosen with the keyboard, it is shown in the chat.
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    gone(&mut app, ".found");
    app.wait_until(".message-row.data-current", |rows| rows.len() == 1);
}

#[test]
fn a_mention_opens_its_chat_where_that_lives() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    app.click(".sd-mentions").unwrap();
    let contexts = app.wait_until(".found-context", |all| !all.is_empty());
    app.wait_until(FOUND, nth(0, |one| one.focused));
    picture(&mut app, "mentions.png");
    let context = contexts[0].text.clone().unwrap();
    let found = app.find(FOUND).unwrap();
    app.click_on(&found[0], Button::Left).unwrap();
    gone(&mut app, ".found");
    says(&mut app, TITLE, &[context.trim_start_matches('#')]);
    app.wait_until(WORDS, |all| !all.is_empty());
    picture(&mut app, "mention-opened.png");
}

#[test]
fn a_long_topic_opens() {
    let display = Display::start(900, 800).unwrap();
    let mut app = demo(&display);
    let rows = first_space(&mut app);
    app.click_on(&rows[1], Button::Left).unwrap();
    app.wait_for(".topic-text");
    let short = app.wait_for(".chat-header").height;
    picture(&mut app, "topic.png");
    app.click(".topic").unwrap();
    app.wait_for(".chat-header.data-expanded");
    picture(&mut app, "topic-open.png");
    app.wait_until(".chat-header.data-expanded", |all| {
        all.len() == 1 && all[0].height > short
    });
    picture(&mut app, "topic-open.png");
    app.click(".topic").unwrap();
    app.wait_until(".chat-header", nth(0, |one| one.height <= short));
}
