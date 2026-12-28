//! Editing messages in the demo, and the previews of links, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, demo_with, item, nth, open, picture, scroll_until, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const COMPOSER: &str = ".sd-composer .composer-text";
const EDITOR: &str = ".message-editor .composer-text";
const WORDS: &str = ".sd-message-body .words";
const LINK: &str = ".link-bar-title";
/// How the text of an edited message ends: with the place of the tag that says so.
const EDITED: char = '\u{fffc}';

fn press(app: &App<'_>, key: Key) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

/// Waits until this is in the field, and the field has the focus.
#[track_caller]
fn says(app: &mut App<'_>, field: &str, wanted: &str) {
    app.wait_until(field, |fields| {
        fields.len() == 1 && fields[0].focused && fields[0].text.as_deref() == Some(wanted)
    });
}

/// Writes a message, which is then the last one of the chat.
#[track_caller]
fn send(app: &mut App<'_>, text: &str) {
    app.display.type_text(text).unwrap();
    says(app, COMPOSER, text);
    press(app, Key::ENTER);
    app.wait_until(WORDS, |all| texts(all).last() == Some(&text));
    says(app, COMPOSER, "");
    is_sent(app);
}

/// Before that a message can't be edited.
fn is_sent(app: &mut App<'_>) {
    app.wait_until(".message-mark.data-status-pending", <[Node]>::is_empty);
}

fn is_closed(app: &mut App<'_>) {
    app.wait_until(EDITOR, <[Node]>::is_empty);
}

/// The message with this text.
fn message(app: &mut App<'_>, text: &str) -> Node {
    let is_it = |node: &Node| {
        let says = node.text.as_deref().unwrap_or_default();
        says.trim_end_matches(EDITED) == text
    };
    let all = app.wait_until(WORDS, |all| all.iter().any(is_it));
    all.into_iter().find(is_it).unwrap()
}

#[test]
fn up_edits_the_last_message_and_enter_saves_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    send(&mut app, "see you at eigt");
    press(&app, Key::UP);
    says(&mut app, EDITOR, "see you at eigt");
    picture(&mut app, "editor.png");
    press(&app, Key::BACKSPACE);
    display.type_text("ht").unwrap();
    says(&mut app, EDITOR, "see you at eight");
    // Another line makes room for itself.
    let low = app.wait_for(EDITOR).height;
    display.key(Key::ENTER, Modifiers::SHIFT).unwrap();
    app.wait_until(EDITOR, nth(0, |one| one.height > 1.5 * low));
    display.type_text("or nine").unwrap();
    press(&app, Key::ENTER);
    is_closed(&mut app);
    message(&mut app, "see you at eight\nor nine");
    app.wait_until(".edited", |tags| !tags.is_empty());
    says(&mut app, COMPOSER, "");

    // Escape leaves it as it was.
    press(&app, Key::UP);
    says(&mut app, EDITOR, "see you at eight\nor nine");
    display.type_text(" no").unwrap();
    press(&app, Key::ESCAPE);
    is_closed(&mut app);
    message(&mut app, "see you at eight\nor nine");
    says(&mut app, COMPOSER, "");
}

#[test]
fn keys_that_come_at_once_leave_the_focus_where_the_last_one_put_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    send(&mut app, "one");
    // The first has the message come into view, which takes a moment.
    for _ in 0..5 {
        press(&app, Key::UP);
        press(&app, Key::ESCAPE);
    }
    display.type_text("two").unwrap();
    says(&mut app, COMPOSER, "two");
}

#[test]
fn the_menu_opens_it_and_its_words_can_be_pressed() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    send(&mut app, "one");
    for (press, reads) in [("cancel", "one"), ("save", "one more")] {
        let row = message(&mut app, "one");
        app.click_on(&row, Button::Right).unwrap();
        let edit = item(&mut app, "Edit message");
        app.click_on(&edit, Button::Left).unwrap();
        says(&mut app, EDITOR, "one");
        display.type_text(" more").unwrap();
        says(&mut app, EDITOR, "one more");
        // A press in the text is one in the text, not on the message.
        let field = app.wait_for(EDITOR);
        app.click_on(&field, Button::Left).unwrap();
        says(&mut app, EDITOR, "one more");
        let links = app.find(".editor-link").unwrap();
        let link = links.iter().find(|l| l.text.as_deref() == Some(press));
        app.click_on(link.unwrap(), Button::Left).unwrap();
        is_closed(&mut app);
        message(&mut app, reads);
        says(&mut app, COMPOSER, "");
    }
}

#[test]
fn what_is_typed_stays_when_the_message_is_scrolled_away() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    send(&mut app, "wait for me");
    press(&app, Key::UP);
    says(&mut app, EDITOR, "wait for me");
    display.type_text(" please").unwrap();
    says(&mut app, EDITOR, "wait for me please");
    // The user writes something else meanwhile, and is not interrupted when it comes back.
    app.click(COMPOSER).unwrap();
    says(&mut app, COMPOSER, "");
    display.move_pointer(700, 300).unwrap();
    scroll_until(&mut app, -10, EDITOR, <[Node]>::is_empty);
    scroll_until(&mut app, 10, EDITOR, |field| !field.is_empty());
    app.wait_until(EDITOR, |field| texts(field) == ["wait for me please"]);
    says(&mut app, COMPOSER, "");
}

#[test]
fn a_link_gets_a_preview_that_can_be_taken_off() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["previews"]);
    open(&mut app, "Priya Castellan");
    display.type_text("https://example.com/route ").unwrap();
    app.wait_until(LINK, |titles| {
        texts(titles) == ["The route along the river"]
    });
    let host = app.wait_for(".link-bar-host");
    assert_eq!(host.text.as_deref(), Some("example.com"));
    picture(&mut app, "link-bar.png");
    press(&app, Key::ENTER);
    app.wait_until(LINK, <[Node]>::is_empty);
    app.wait_until(".link-title", |cards| cards.len() == 1);
    is_sent(&mut app);

    // It is the message's own from now on, until the user takes it off.
    press(&app, Key::UP);
    says(&mut app, EDITOR, "https://example.com/route");
    app.wait_until(LINK, |titles| titles.len() == 1);
    picture(&mut app, "editor-link.png");
    app.click(".link-bar .remove").unwrap();
    app.wait_until(LINK, <[Node]>::is_empty);
    says(&mut app, EDITOR, "https://example.com/route");
    display.type_text(" now").unwrap();
    press(&app, Key::ENTER);
    is_closed(&mut app);
    app.wait_until(".link-title", <[Node]>::is_empty);
}

#[test]
fn what_is_typed_stays_when_another_message_is_edited() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    send(&mut app, "one");
    send(&mut app, "two");
    press(&app, Key::UP);
    says(&mut app, EDITOR, "two");
    display.type_text(" plus").unwrap();
    says(&mut app, EDITOR, "two plus");
    // From message to message, as the user would.
    for (text, reads) in [("one", "one"), ("two", "two plus")] {
        let words = message(&mut app, text);
        app.click_on(&words, Button::Left).unwrap();
        common::has_focus(&mut app, ".message-row.data-current");
        display.key('e', Modifiers::NONE).unwrap();
        says(&mut app, EDITOR, reads);
    }
}

#[test]
fn a_link_added_later_loses_what_it_is_tracked_with_too() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    send(&mut app, "a link");
    press(&app, Key::UP);
    says(&mut app, EDITOR, "a link");
    display
        .type_text(" https://example.org/b?fbclid=zzz&r=2")
        .unwrap();
    press(&app, Key::ENTER);
    is_closed(&mut app);
    message(&mut app, "a link https://example.org/b?r=2");
}
