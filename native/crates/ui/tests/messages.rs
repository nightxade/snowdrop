//! What can be done with a message of the demo account, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{
    COMPOSER, CURRENT, PENDING, WORDS, demo, enter_message, item, nth, open, picture, tab_to, texts,
};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

/// The words of a message that has `part` in them.
fn message(app: &mut App<'_>, part: &str) -> Node {
    let has = |node: &Node| node.text.as_deref().is_some_and(|text| text.contains(part));
    let all = app.wait_until(WORDS, |all| all.iter().any(has));
    all.into_iter().find(has).unwrap()
}

/// Opens the menu of a message and takes one of its entries.
fn choose(app: &mut App<'_>, part: &str, entry: &str) {
    let on = message(app, part);
    app.click_on(&on, Button::Right).unwrap();
    let entry = item(app, entry);
    app.click_on(&entry, Button::Left).unwrap();
}

fn told(app: &mut App<'_>, what: &str) {
    app.wait_until(".toast .title", |toasts| texts(toasts).contains(&what));
}

/// A message of the user's own in the chat, and the last words in it.
fn own_last(app: &mut App<'_>) -> String {
    let last = app.wait_until(WORDS, |all| all.len() > 5).pop().unwrap();
    last.text.unwrap()
}

#[test]
fn a_message_has_a_menu() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let last = own_last(&mut app);
    let on = message(&mut app, &last);
    app.click_on(&on, Button::Right).unwrap();
    app.wait_until(".menu-item", |items| items.len() > 5);
    picture(&mut app, "message-menu.png");
    let copy = item(&mut app, "Copy text");
    app.click_on(&copy, Button::Left).unwrap();
    told(&mut app, "Copied message text");
}

#[test]
fn a_deletion_shows_the_message_and_asks() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let last = own_last(&mut app);
    choose(&mut app, &last, "Delete for me");
    let shown = app.wait_for(".modal .excerpt-text");
    assert_eq!(shown.text.as_deref(), Some(last.as_str()));
    picture(&mut app, "delete-message.png");
    // One of the widths a dialog has, at nine tenths: that is what 100% is drawn at.
    let width = app.wait_for(".modal").width;
    let fits = |of: f64| (width - of * 0.9).abs() <= 1.0;
    assert!([360.0, 440.0].into_iter().any(fits), "{width}");
    // Turned away from, nothing happens.
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    message(&mut app, &last);
    // The button that does it has the focus.
    choose(&mut app, &last, "Delete for me");
    app.wait_until(".modal .button.danger", |b| b.iter().any(|b| b.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(WORDS, |all| !texts(all).contains(&last.as_str()));
    app.wait_until(".modal", <[Node]>::is_empty);
}

#[test]
fn a_message_says_when_it_was_sent_and_to_whom() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let last = own_last(&mut app);
    choose(&mut app, &last, "Message details");
    let labels = app.wait_until(".modal .fact-label", |labels| !labels.is_empty());
    assert_eq!(texts(&labels)[0], "Sent");
    assert_eq!(app.find(".modal .person-name").unwrap().len(), 1);
    picture(&mut app, "message-details.png");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
}

#[test]
fn a_pin_is_confirmed_and_seen_on_the_message() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let last = own_last(&mut app);
    choose(&mut app, &last, "Pin message");
    app.wait_for(".modal .excerpt");
    picture(&mut app, "pin-message.png");
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    told(&mut app, "Message pinned");
}

// The keyboard

const BAR: &str = ".sd-hover-bar";

/// The words of the message that has the focus.
fn focused(app: &mut App<'_>) -> Option<String> {
    let row = app
        .find(CURRENT)
        .unwrap()
        .into_iter()
        .find(|row| row.focused)?;
    let inside = |node: &Node| node.y >= row.y && node.y + node.height <= row.y + row.height + 1.0;
    let words = app.find(WORDS).unwrap();
    words.into_iter().find(inside)?.text
}

/// The messages of the chat by what they say, from the oldest on screen.
fn said(app: &mut App<'_>) -> Vec<String> {
    let all = app.wait_until(WORDS, |all| all.len() > 5);
    texts(&all).into_iter().map(str::to_owned).collect()
}

/// Presses on the newest message, which gives it the focus.
fn press_newest(app: &mut App<'_>) -> Vec<String> {
    let said = said(app);
    let on = message(app, said.last().unwrap());
    app.click_on(&on, Button::Left).unwrap();
    app.wait_until(CURRENT, |rows| rows.iter().any(|row| row.focused));
    said
}

#[test]
fn the_arrows_go_from_message_to_message() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let said = press_newest(&mut app);
    let count = said.len();
    assert_eq!(focused(&mut app).as_ref(), said.last());
    for step in 1..=3 {
        display.key(Key::UP, Modifiers::NONE).unwrap();
        let on = &said[count - 1 - step];
        app.wait_until(CURRENT, |rows| rows.len() == 1 && rows[0].focused);
        assert_eq!(focused(&mut app).as_ref(), Some(on), "{step} up");
    }
    // The bar would cover the message above.
    display.move_pointer(5, 5).unwrap();
    app.wait_until(BAR, <[Node]>::is_empty);
    picture(&mut app, "keyboard.png");
    display.key(Key::DOWN, Modifiers::NONE).unwrap();
    app.wait_until(CURRENT, nth(0, |one| one.focused));
    assert_eq!(focused(&mut app).as_ref(), Some(&said[count - 3]));
    // Far enough up it scrolls along.
    let pane = app.wait_for(".sd-message-pane");
    for _ in 0..40 {
        display.key(Key::UP, Modifiers::NONE).unwrap();
    }
    let rows = app.wait_until(CURRENT, |rows| {
        rows.iter().any(|row| row.focused && row.y < pane.y + 200.0)
    });
    assert!(rows[0].y >= pane.y - 1.0, "{rows:?}");
}

#[test]
fn enter_goes_into_a_message_and_escape_out_of_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let said = press_newest(&mut app);
    display.move_pointer(5, 5).unwrap();
    app.wait_until(BAR, <[Node]>::is_empty);
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".quick-reaction", |quick| {
        quick.first().is_some_and(|q| q.focused)
    });
    picture(&mut app, "entered.png");
    display.key(Key::TAB, Modifiers::NONE).unwrap();
    app.wait_until(".quick-reaction", |quick| {
        quick.get(1).is_some_and(|q| q.focused)
    });
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(CURRENT, |rows| rows.iter().any(|row| row.focused));
    app.wait_until(BAR, <[Node]>::is_empty);
    assert_eq!(focused(&mut app).as_ref(), said.last());
}

#[test]
fn deleting_by_key_asks_and_goes_on_to_the_next() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let said = press_newest(&mut app);
    let count = said.len();
    display.key(Key::UP, Modifiers::NONE).unwrap();
    display.key(Key::DELETE, Modifiers::NONE).unwrap();
    let shown = app.wait_for(".modal .excerpt-text");
    assert_eq!(shown.text.as_ref(), Some(&said[count - 2]));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    app.wait_until(CURRENT, |rows| rows.iter().any(|row| row.focused));
    assert_eq!(focused(&mut app).as_ref(), said.last());
    // Without the question. There is no next one, so it is the one before.
    let held = Modifiers::CTRL | Modifiers::SHIFT;
    display.key(Key::DELETE, held).unwrap();
    app.wait_until(CURRENT, |rows| rows.iter().any(|row| row.focused));
    assert!(app.find(".modal").unwrap().is_empty());
    assert_ne!(focused(&mut app).as_ref(), said.last());
}

#[test]
fn the_bar_comes_with_the_pointer() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let said = said(&mut app);
    let last = message(&mut app, said.last().unwrap());
    app.hover_on(&last).unwrap();
    let bar = app.wait_for(BAR);
    picture(&mut app, "hover-bar.png");
    // It can be reached, though it is mostly over the message above.
    let quick = app.find(".quick-reaction").unwrap();
    app.click_on(&quick[0], Button::Left).unwrap();
    // It stays, and goes up with the message, which has a reaction under it now.
    let bar = app
        .wait_until(BAR, |now| {
            now.first().is_some_and(|now| now.y < bar.y - 10.0)
        })
        .swap_remove(0);
    // While the keys are held it deletes at once.
    display.hold(Modifiers::CTRL | Modifiers::SHIFT).unwrap();
    app.hover_on(&bar).unwrap();
    let delete = app.wait_for(".sd-hover-bar .danger");
    picture(&mut app, "quick-delete.png");
    display.hold(Modifiers::NONE).unwrap();
    app.hover_on(&bar).unwrap();
    app.wait_until(".sd-hover-bar .danger", <[Node]>::is_empty);
    // Where that was is the button of the menu again, which keeps the bar.
    app.click_at(delete.middle(), Button::Left).unwrap();
    app.wait_until(".menu-item", |items| items.len() > 5);
    app.wait_for(BAR);
    picture(&mut app, "more-menu.png");
}

/// The message under it gets its bar then, and the pointer leaves both at once.
#[test]
fn a_dialog_closes_over_a_bar_that_the_pointer_is_on() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let press = |key| display.key(key, Modifiers::NONE).unwrap();
    open(&mut app, "Rafferty Obi");
    // A letter goes to the composer, and Escape leaves that for the messages.
    display.type_text("x").unwrap();
    app.wait_until(COMPOSER, nth(0, |one| one.focused));
    press(Key::BACKSPACE);
    let last = app.wait_until(WORDS, |all| all.len() > 5).pop().unwrap();
    app.hover_on(&last).unwrap();
    let button = app.wait_until(".quick-reaction", |buttons| buttons.len() == 3);
    app.hover_on(&button[1]).unwrap();
    press(Key::ESCAPE);
    press(Key::UP);
    press(Key::UP);
    press(Key::DELETE);
    app.wait_until(".modal", |modals| modals.len() == 1);
    app.wait_until(".sd-hover-bar", <[Node]>::is_empty);
    press(Key::ESCAPE);
    app.wait_until(".modal", <[Node]>::is_empty);
    app.wait_until(".sd-hover-bar", |bars| bars.len() == 1);
    open(&mut app, "Priya Castellan");
}

#[test]
fn tab_goes_past_the_messages() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let words = app.wait_until(".sd-message-body .words", |all| all.len() > 3);
    app.click_on(words.last().unwrap(), Button::Left).unwrap();
    app.wait_until(".message-row", |rows| rows.iter().any(|row| row.focused));
    display.key(Key::TAB, Modifiers::NONE).unwrap();
    app.wait_until(".composer-text", nth(0, |one| one.focused));
}

#[test]
fn a_message_that_arrives_leaves_the_focus_on_its_author() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    app.happens(&json!({"what": "slow", "call": "receipts", "ms": 60_000}));
    open(&mut app, "Book Nook");
    app.click(COMPOSER).unwrap();
    display.type_text("see you there").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    // It is drawn anew once it is sent.
    message(&mut app, "see you there");
    app.wait_until(PENDING, <[Node]>::is_empty);
    let words = message(&mut app, "see you there");
    app.click_on(&words, Button::Left).unwrap();
    app.wait_until(".message-row", |rows| rows.iter().any(|row| row.focused));
    enter_message(&mut app);
    let is_on = |names: &[Node]| names.iter().any(|name| name.focused);
    tab_to(&mut app, ".message-name", is_on);
    let sent = app.find(".message-mark.sd-message-status").unwrap();
    let is_read = |mark: &Node| mark.classes.iter().any(|class| class == "data-status-read");
    assert!(!is_read(sent.last().unwrap()));
    // It is drawn again when it came further.
    app.happens(&json!({"what": "receipts", "chat": "books", "read": true}));
    app.wait_until(".message-header .message-mark.sd-message-status", |marks| {
        marks.last().is_some_and(is_read)
    });
    app.wait_until(".message-name", is_on);
}
