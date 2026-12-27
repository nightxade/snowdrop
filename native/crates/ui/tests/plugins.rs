//! What plugins put on the screen of the demo, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo_with, item, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TOASTS: &str = ".toast .title";

fn says(app: &mut App<'_>, part: &str) -> Node {
    let has = |node: &Node| node.text.as_deref().is_some_and(|text| text.contains(part));
    let all = app.wait_until(".sd-message-body .words", |all| all.iter().any(has));
    all.into_iter().find(has).unwrap()
}

#[test]
fn a_message_shows_what_the_plugins_know_of_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["plugins"]);
    open(&mut app, "Lucía Fenwick");
    says(&mut app, "And a second lunch");
    let words = app.wait_until(".beside.keyword .beside-text", |all| !all.is_empty());
    assert_eq!(
        texts(&words),
        ["lunch"],
        "beside the name, not in each message"
    );
    let notes = app.find(".beside.note-badge .beside-text").unwrap();
    assert!(texts(&notes).iter().all(|note| *note == "she/her"));
    let ago = app.find(".beside.ago .beside-text").unwrap();
    assert!(!ago.is_empty());
    let times = app.find(".time.data-variant-header").unwrap();
    assert!(times.is_empty(), "how long ago takes its place");
    picture(&mut app, "plugins-badges.png");

    let on = says(&mut app, "And a second lunch");
    app.click_on(&on, Button::Right).unwrap();
    picture(&mut app, "plugins-menu.png");
    let count = item(&mut app, "Word count");
    app.click_on(&count, Button::Left).unwrap();
    let is_told = |toasts: &[Node]| texts(toasts).contains(&"5 words · 24 characters");
    app.wait_until(TOASTS, is_told);
    app.click_on(&on, Button::Left).unwrap();
    // With reactions, reply and the menu, and one for each of the two tools.
    app.wait_until(".sd-hover-bar .icon-button", |all| all.len() == 5);
    picture(&mut app, "plugins-bar.png");
}

#[test]
fn a_command_is_picked_and_sent() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["plugins"]);
    open(&mut app, "Lucía Fenwick");
    app.click(".sd-composer .composer-text").unwrap();
    display.type_text("/s").unwrap();
    let offered = app.wait_until(".suggestion .primary", |all| all.len() == 2);
    assert_eq!(texts(&offered), ["/shrug", "/spoiler"]);
    picture(&mut app, "plugins-commands.png");
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".suggestion", <[Node]>::is_empty);
    display.type_text("fine").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    says(&mut app, "fine ¯\\_(ツ)_/¯");
}
