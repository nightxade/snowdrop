//! Writing messages in the demo, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{CURRENT, WORDS, demo, demo_with, item, key, nth, open, picture, row, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TEXT: &str = ".composer-text";
const OFFERED: &str = ".suggestion";

fn text(app: &mut App<'_>) -> String {
    app.wait_for(TEXT).text.unwrap()
}

/// Waits until this is in the field, and the field has the focus.
fn says(app: &mut App<'_>, wanted: &str) {
    app.wait_until(TEXT, |fields| {
        fields.len() == 1 && fields[0].focused && fields[0].text.as_deref() == Some(wanted)
    });
}

/// Waits until the last message in the chat is this.
fn last_is(app: &mut App<'_>, wanted: &str) {
    app.wait_until(WORDS, |all| texts(all).last() == Some(&wanted));
}

fn with_ctrl(display: &Display, letter: &str) {
    display.hold(Modifiers::CTRL).unwrap();
    display.type_text(letter).unwrap();
    display.hold(Modifiers::NONE).unwrap();
}

fn button(app: &mut App<'_>, class: &str, label: &str) -> Node {
    let labels = app.wait_until(class, |all| texts(all).contains(&label));
    let is_it = |node: &Node| node.text.as_deref() == Some(label);
    labels.into_iter().find(is_it).unwrap()
}

#[test]
fn a_letter_goes_to_the_composer_and_enter_sends_what_is_there() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    assert_eq!(
        app.wait_for(".composer-placeholder").text.unwrap(),
        "Message @Priya Castellan"
    );
    // The focus is on the row in the sidebar.
    display.type_text("two").unwrap();
    says(&mut app, "two");
    assert!(app.find(".composer-placeholder").unwrap().is_empty());
    let low = app.wait_for(TEXT).height;
    let (field, button) = (app.wait_for(TEXT), app.wait_for(".composer-emoji"));
    let middle = |node: &Node| node.y + node.height / 2.0;
    let apart = (middle(&field) - middle(&button)).abs();
    assert!(
        apart < 1.5,
        "one line is {apart} px off the button beside it"
    );
    display.key(Key::ENTER, Modifiers::SHIFT).unwrap();
    display.type_text("lines").unwrap();
    says(&mut app, "two\nlines");
    // It is as high as both lines, and shows both.
    app.wait_until(TEXT, nth(0, |one| one.height > 1.5 * low));
    let room = app.wait_for(".composer-scroller");
    let field = app.wait_for(TEXT);
    assert!(field.y >= room.y - 0.5, "{field:?} in {room:?}");
    picture(&mut app, "composer.png");
    key(&app, Key::ENTER);
    last_is(&mut app, "two\nlines");
    says(&mut app, "");
    app.wait_until(TEXT, nth(0, |one| (one.height - low).abs() < 1.0));
}

#[test]
fn where_shift_enter_sends_enter_begins_a_line() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["shift-sends"]);
    open(&mut app, "Priya Castellan");
    display.type_text("two").unwrap();
    says(&mut app, "two");
    key(&app, Key::ENTER);
    display.type_text("lines").unwrap();
    says(&mut app, "two\nlines");
    display.key(Key::ENTER, Modifiers::SHIFT).unwrap();
    last_is(&mut app, "two\nlines");
    says(&mut app, "");
}

#[test]
fn a_draft_waits_in_its_chat() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    display.type_text("not yet @n").unwrap();
    says(&mut app, "not yet @n");
    open(&mut app, "Book Nook");
    assert_eq!(text(&mut app), "");
    open(&mut app, "Priya Castellan");
    assert_eq!(text(&mut app), "not yet @n");
    // Nothing is offered for what was there before the user came.
    assert!(app.find(OFFERED).unwrap().is_empty());
}

#[test]
fn someone_is_mentioned_with_the_arrows_and_with_the_mouse() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Book Nook");
    display.type_text("@").unwrap();
    let rows = app.wait_until(OFFERED, |rows| rows.len() > 2);
    let names = app.find(".suggestion .primary").unwrap();
    let names: Vec<String> = names.into_iter().filter_map(|n| n.text).collect();
    assert!(rows[0].classes.iter().any(|class| class == "data-selected"));
    picture(&mut app, "suggestions.png");
    key(&app, Key::DOWN);
    app.wait_until(
        OFFERED,
        nth(1, |one| {
            one.classes.iter().any(|class| class == "data-selected")
        }),
    );
    key(&app, Key::TAB);
    says(&mut app, &format!("@{} ", names[1]));
    app.wait_until(OFFERED, <[Node]>::is_empty);

    // Escape is for the list first, and it does not come back for the same word.
    display.type_text("and @").unwrap();
    app.wait_until(OFFERED, |rows| !rows.is_empty());
    key(&app, Key::ESCAPE);
    app.wait_until(OFFERED, <[Node]>::is_empty);
    let text = format!("@{} and @", names[1]);
    says(&mut app, &text);
    key(&app, Key::ENTER);
    // As a mention is drawn, and not as the text would be.
    last_is(&mut app, &format!("\u{a0}@{}\u{a0} and @", names[1]));

    display.type_text("@").unwrap();
    let rows = app.wait_until(OFFERED, |rows| rows.len() > 2);
    app.click_on(&rows[2], Button::Left).unwrap();
    says(&mut app, &format!("@{} ", names[2]));
    app.wait_until(OFFERED, <[Node]>::is_empty);
}

#[test]
fn an_emoji_is_typed_by_name_and_picked_from_the_button() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    display.type_text(":tada").unwrap();
    app.wait_until(OFFERED, |rows| !rows.is_empty());
    key(&app, Key::ENTER);
    says(&mut app, "🎉");
    app.click(".composer-emoji").unwrap();
    app.wait_until(".emoji-picker", |open| open.len() == 1);
    picture(&mut app, "composer-emoji.png");
    display.type_text("hedgehog").unwrap();
    app.wait_until(".emoji-choice", |cells| {
        cells.len() < 10 && texts(cells).contains(&"🦔")
    });
    key(&app, Key::ENTER);
    says(&mut app, "🎉🦔");
}

#[test]
fn bold_goes_around_what_is_selected_and_undo_takes_it_back() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    display.type_text("so good").unwrap();
    for _ in 0..4 {
        display.key(Key::LEFT, Modifiers::SHIFT).unwrap();
    }
    with_ctrl(&display, "b");
    says(&mut app, "so **good**");
    with_ctrl(&display, "b");
    says(&mut app, "so good");
    with_ctrl(&display, "z");
    says(&mut app, "so **good**");
}

#[test]
fn a_message_is_answered_and_escape_takes_one_thing_back_at_a_time() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    let reply = |app: &mut App<'_>| {
        let words = app.wait_until(WORDS, |all| !all.is_empty());
        app.click_on(words.last().unwrap(), Button::Right).unwrap();
        let entry = item(app, "Reply");
        app.click_on(&entry, Button::Left).unwrap();
        app.wait_until(".sd-reply-bar", |bars| bars.len() == 1);
    };
    reply(&mut app);
    says(&mut app, "");
    picture(&mut app, "reply.png");
    key(&app, Key::ESCAPE);
    app.wait_until(".sd-reply-bar", <[Node]>::is_empty);
    says(&mut app, "");
    reply(&mut app);
    display.type_text("yes").unwrap();
    key(&app, Key::ENTER);
    last_is(&mut app, "yes");
    app.wait_until(".sd-reply-bar", <[Node]>::is_empty);
    // With nothing left to take back it goes to the messages, and a letter comes back.
    display.type_text("a").unwrap();
    key(&app, Key::ESCAPE);
    app.wait_until(CURRENT, |rows| rows.iter().any(|row| row.focused));
    display.type_text("b").unwrap();
    says(&mut app, "ab");
}

#[test]
fn a_request_is_accepted_and_the_user_can_write() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Marlowe Quist");
    app.wait_until(".request-bar", |bars| bars.len() == 1);
    assert!(app.find(TEXT).unwrap().is_empty());
    picture(&mut app, "request.png");
    let accept = button(&mut app, ".request-actions .button", "Accept");
    app.click_on(&accept, Button::Left).unwrap();
    says(&mut app, "");
    assert!(app.find(".request-bar").unwrap().is_empty());
}

#[test]
fn a_request_is_blocked_unblocked_and_deleted() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Marlowe Quist");
    let press_on = |app: &mut App<'_>, class: &str, label: &str| {
        let found = button(app, class, label);
        app.click_on(&found, Button::Left).unwrap();
    };
    let (bar, dialog) = (".request-actions .button", ".modal-footer .button");
    press_on(&mut app, bar, "Block");
    press_on(&mut app, dialog, "Block");
    button(&mut app, bar, "Unblock");
    app.wait_until(".modal-footer", <[Node]>::is_empty);
    picture(&mut app, "blocked.png");
    press_on(&mut app, bar, "Delete");
    press_on(&mut app, dialog, "Delete");
    app.wait_until(".modal-footer", <[Node]>::is_empty);
    app.wait_until(".sd-conversation-row .title", |titles| {
        !texts(titles).contains(&"Marlowe Quist")
    });
    assert!(app.find(".request-bar").unwrap().is_empty());
    row(&mut app, "Priya Castellan");
}

#[test]
fn what_follows_a_command_is_sent_as_it_was_typed() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["no-markdown"]);
    open(&mut app, "Priya Castellan");
    display.type_text("/shrug keep *these* literal").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(common::WORDS, |all| {
        let last = texts(all).last().copied().unwrap_or_default();
        last.starts_with("keep *these* literal") && last.contains('\u{30c4}')
    });
}
