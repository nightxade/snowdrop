//! The commands about messages in the demo, with real keys.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, demo_with, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const COMPOSER: &str = ".sd-composer .composer-text";
const EDITOR: &str = ".message-editor .composer-text";
const WORDS: &str = ".sd-message-body .words";
const REPLY: &str = ".sd-reply-bar";
const CURRENT: &str = ".message-row.data-current";
const PANE: &str = ".sd-message-pane";

fn older(app: &App<'_>, held: Modifiers) {
    app.display.key(Key::UP, Modifiers::CTRL | held).unwrap();
}

fn newer(app: &App<'_>, held: Modifiers) {
    app.display.key(Key::DOWN, Modifiers::CTRL | held).unwrap();
}

fn says(app: &mut App<'_>, field: &str, wanted: &str) {
    app.wait_until(field, |fields| {
        fields.len() == 1 && fields[0].focused && fields[0].text.as_deref() == Some(wanted)
    });
}

/// Writes a message, which is then the last one of the chat, and sent.
fn send(app: &mut App<'_>, text: &str) {
    app.display.type_text(text).unwrap();
    says(app, COMPOSER, text);
    app.display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(WORDS, |all| texts(all).last() == Some(&text));
    says(app, COMPOSER, "");
    app.wait_until(".message-mark.data-status-pending", <[Node]>::is_empty);
}

/// Waits until this message is the one that is answered.
fn answers(app: &mut App<'_>, text: &str) {
    let answered = |app: &mut App<'_>| {
        let row = app.find(".message-row.data-reply-target").unwrap().pop()?;
        let words = app.find(WORDS).unwrap();
        words.into_iter().find(|words| is_inside(words, &row))?.text
    };
    for _ in 0..100 {
        if answered(app).as_deref() == Some(text) && app.find(REPLY).unwrap().len() == 1 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    panic!("{:?} is answered", answered(app));
}

fn is_inside(part: &Node, row: &Node) -> bool {
    part.y >= row.y && part.y + part.height <= row.y + row.height + 1.0
}

/// The message that has the focus, by its words.
fn focused(app: &mut App<'_>) -> Option<(Node, String)> {
    let rows = app.find(CURRENT).unwrap();
    let row = rows.into_iter().find(|row| row.focused)?;
    let words = app.find(WORDS).unwrap();
    let text = words
        .into_iter()
        .find(|words| is_inside(words, &row))
        .and_then(|words| words.text);
    Some((row, text.unwrap_or_default()))
}

/// Waits until a message has the focus that `is_it` takes, and the view rests: the rows and their
/// words are asked for one after the other.
#[track_caller]
fn wait_focused(app: &mut App<'_>, is_it: impl Fn(&Node, &str) -> bool) -> (Node, String) {
    let mut last = None;
    for _ in 0..100 {
        let before = std::mem::replace(&mut last, focused(app));
        if let Some((row, text)) = &last
            && is_it(row, text)
            && before.is_some_and(|(at, said)| (at.y - row.y).abs() < 0.5 && said == *text)
        {
            return last.unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    panic!("the focus is on {last:?}");
}

fn types(display: &Display, keys: &str) {
    display.type_text(keys).unwrap();
}

/// Writes these, and gives the last one the focus.
fn three(app: &mut App<'_>) {
    open(app, "Priya Castellan");
    for text in ["first of three", "second of three", "third of three"] {
        send(app, text);
    }
    let all = app.find(WORDS).unwrap();
    app.click_on(all.last().unwrap(), Button::Left).unwrap();
    wait_focused(app, |_, text| text == "third of three");
}

#[test]
fn an_answer_is_moved_from_message_to_message_from_the_composer() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    for text in ["first of three", "second of three", "third of three"] {
        send(&mut app, text);
    }
    types(&display, "half a word");
    says(&mut app, COMPOSER, "half a word");
    older(&app, Modifiers::NONE);
    answers(&mut app, "third of three");
    older(&app, Modifiers::NONE);
    answers(&mut app, "second of three");
    older(&app, Modifiers::NONE);
    answers(&mut app, "first of three");
    says(&mut app, COMPOSER, "half a word");
    picture(&mut app, "quick-reply.png");
    newer(&app, Modifiers::NONE);
    answers(&mut app, "second of three");
    newer(&app, Modifiers::NONE);
    answers(&mut app, "third of three");
    newer(&app, Modifiers::NONE);
    app.wait_until(REPLY, <[Node]>::is_empty);
    says(&mut app, COMPOSER, "half a word");
}

#[test]
fn what_is_answered_comes_into_view_and_the_view_rests_otherwise() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let last = app.wait_until(WORDS, |all| all.len() > 5).pop().unwrap();
    app.click(".composer-text").unwrap();
    older(&app, Modifiers::NONE);
    app.wait_until(".sd-reply-bar", |bars| bars.len() == 1);
    // The bar takes its room from below; the end stays in view.
    let now = app.find(WORDS).unwrap().pop().unwrap();
    assert_eq!(now.text, last.text);
    let pane = app.wait_for(PANE);
    for _ in 0..25 {
        older(&app, Modifiers::NONE);
    }
    app.wait_until(".message-row.data-reply-target", |rows| {
        let inside = |row: &Node| row.y >= pane.y && row.y + row.height <= pane.y + pane.height;
        rows.iter().any(inside)
    });
    app.wait_until(WORDS, |all| all.last().unwrap().text != last.text);
    picture(&mut app, "quick-reply-far.png");
}

#[test]
fn an_edit_is_moved_through_ones_own_messages_and_keeps_what_was_typed() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    for text in ["first of three", "second of three", "third of three"] {
        send(&mut app, text);
    }
    older(&app, Modifiers::SHIFT);
    says(&mut app, EDITOR, "third of three");
    types(&display, "!");
    says(&mut app, EDITOR, "third of three!");
    older(&app, Modifiers::SHIFT);
    says(&mut app, EDITOR, "second of three");
    newer(&app, Modifiers::SHIFT);
    says(&mut app, EDITOR, "third of three!");
    newer(&app, Modifiers::SHIFT);
    app.wait_until(EDITOR, <[Node]>::is_empty);
    says(&mut app, COMPOSER, "");
    older(&app, Modifiers::SHIFT);
    says(&mut app, EDITOR, "third of three!");
}

#[test]
fn the_keys_of_an_open_list_are_its_own() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    send(&mut app, "first of three");
    types(&display, ":smi");
    app.wait_until(".suggestion", |all| !all.is_empty());
    older(&app, Modifiers::NONE);
    // The key has been through when the next one is seen.
    types(&display, "l");
    says(&mut app, COMPOSER, ":smil");
    assert!(app.find(".sd-reply-bar").unwrap().is_empty());
}

#[test]
fn letters_of_ones_own_go_through_the_messages() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    three(&mut app);
    types(&display, "p");
    wait_focused(&mut app, |_, text| text == "second of three");
    types(&display, "p");
    wait_focused(&mut app, |_, text| text == "first of three");
    types(&display, "n");
    wait_focused(&mut app, |_, text| text == "second of three");
    // In the composer they are letters, and the way back is to where one was.
    types(&display, "i");
    says(&mut app, COMPOSER, "");
    types(&display, "np");
    says(&mut app, COMPOSER, "np");
}

#[test]
fn the_first_and_the_latest_are_a_key_away() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    three(&mut app);
    let pane = app.wait_for(PANE);
    types(&display, "g");
    let (row, _) = wait_focused(&mut app, |_, text| !text.ends_with("of three"));
    assert!(row.y >= pane.y - 1.0 && row.y < pane.y + pane.height);
    picture(&mut app, "first-message.png");
    display.hold(Modifiers::SHIFT).unwrap();
    types(&display, "G");
    display.hold(Modifiers::NONE).unwrap();
    let (row, _) = wait_focused(&mut app, |_, text| text == "third of three");
    assert!(row.y + row.height <= pane.y + pane.height + 1.0);
}

#[test]
fn half_a_page_takes_the_focus_along_and_a_line_leaves_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    three(&mut app);
    let pane = app.wait_for(PANE);
    types(&display, "u");
    let (_, up) = wait_focused(&mut app, |row, text| {
        text != "third of three" && row.y >= pane.y - 1.0
    });
    types(&display, "z");
    let middle = pane.y + pane.height / 2.0;
    let is_central = |row: &Node| (row.y + row.height / 2.0 - middle).abs() < 40.0;
    let (at, _) = wait_focused(&mut app, |row, text| text == up && is_central(row));
    // A line moves what is there.
    types(&display, "k");
    let (moved, _) = wait_focused(&mut app, |row, text| text == up && row.y > at.y + 1.0);
    assert!((moved.y - at.y - 36.0).abs() < 2.0, "{at:?} {moved:?}");
    types(&display, "j");
    wait_focused(&mut app, |row, text| {
        text == up && (row.y - at.y).abs() < 2.0
    });
    // Until it is gone: then the first one that is left has it.
    types(&display, &"k".repeat(20));
    wait_focused(&mut app, |row, text| {
        text != up && row.y + row.height > pane.y + pane.height / 2.0
    });
    types(&display, "d");
    wait_focused(&mut app, |row, text| {
        text != up && row.y < pane.y + pane.height
    });
}

#[test]
fn what_is_done_with_a_message_has_letters_too() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    three(&mut app);
    let on_second = |app: &mut App<'_>| {
        wait_focused(app, |_, text| text == "second of three");
    };
    types(&display, "p");
    on_second(&mut app);
    types(&display, "y");
    app.wait_until(".toast .", |all| {
        texts(all).contains(&"Copied message text")
    });
    types(&display, "m");
    app.wait_until(".toast .", |all| texts(all).contains(&"Copied Markdown"));
    types(&display, "w");
    app.wait_until(".modal", |all| all.len() == 1);
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    on_second(&mut app);
    types(&display, "t");
    app.wait_until(".modal .excerpt-text", |all| {
        texts(all) == ["second of three"]
    });
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    on_second(&mut app);
    types(&display, "s");
    app.wait_until(".emoji-search", |all| all.iter().any(|s| s.focused));
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".emoji-search", <[Node]>::is_empty);
    on_second(&mut app);
    types(&display, "x");
    app.wait_until(".modal .excerpt-text", |all| {
        texts(all) == ["second of three"]
    });
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    on_second(&mut app);
    types(&display, "c");
    says(&mut app, EDITOR, "second of three");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(EDITOR, <[Node]>::is_empty);
    older(&app, Modifiers::NONE);
    answers(&mut app, "third of three");
}

#[test]
fn a_picture_or_what_was_quoted_is_opened_by_a_letter() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    three(&mut app);
    older(&app, Modifiers::NONE);
    older(&app, Modifiers::NONE);
    answers(&mut app, "second of three");
    send(&mut app, "an answer");
    let all = app.find(WORDS).unwrap();
    app.click_on(all.last().unwrap(), Button::Left).unwrap();
    wait_focused(&mut app, |_, text| text == "an answer");
    types(&display, "o");
    wait_focused(&mut app, |_, text| text == "second of three");
    open(&mut app, "Allotment Plot 14");
    app.wait_until(".media-open", |all| !all.is_empty());
    let row = {
        let photo = app.find(".media-open").unwrap().pop().unwrap();
        let rows = app.find(".message-row").unwrap();
        let around = |row: &Node| row.y <= photo.y && row.y + row.height >= photo.y;
        rows.into_iter().find(around).unwrap()
    };
    let beside = Node {
        width: 8.0,
        ..row.clone()
    };
    app.click_on(&beside, Button::Left).unwrap();
    wait_focused(&mut app, |now, _| (now.y - row.y).abs() < 30.0);
    types(&display, "o");
    app.wait_until(".viewer", |all| all.len() == 1);
}
