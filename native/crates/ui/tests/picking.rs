//! Stickers and polls, picked and written with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, item, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const COMPOSER: &str = ".sd-composer .composer-text";
const CELLS: &str = ".sticker-cell";
const TITLE: &str = ".sticker-title";
const PICKER: &str = ".sd-sticker-picker";
const OPTIONS: &str = ".poll-option .input";
const SEND: &str = ".modal-footer .primary";

fn focused(nodes: &[Node]) -> Option<usize> {
    nodes.iter().position(|node| node.focused)
}

fn is_on(app: &mut App<'_>, selector: &str, at: usize) {
    app.wait_until(selector, |nodes| focused(nodes) == Some(at));
}

#[test]
fn a_sticker_is_picked_with_the_keys_and_then_offered_first() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let press = |key| display.key(key, Modifiers::NONE).unwrap();
    open(&mut app, "Rafferty Obi");
    app.click(".composer-stickers").unwrap();
    app.wait_until(TITLE, |title| texts(title) == ["Everyday Moods"]);
    is_on(&mut app, CELLS, 0);
    picture(&mut app, "stickers.png");
    press(Key::RIGHT);
    press(Key::DOWN);
    is_on(&mut app, CELLS, 5);
    // To the next pack, at the same place, and along the packs.
    press(Key::PAGE_DOWN);
    app.wait_until(TITLE, |title| texts(title) == ["Critters"]);
    is_on(&mut app, CELLS, 5);
    press(Key::TAB);
    is_on(&mut app, ".sticker-tab", 2);
    press(Key::RIGHT);
    app.wait_until(TITLE, |title| texts(title) == ["Snack Break"]);
    is_on(&mut app, ".sticker-tab", 3);
    // Escape sends nothing.
    press(Key::ESCAPE);
    app.wait_until(PICKER, <[Node]>::is_empty);
    app.wait_until(COMPOSER, |field| field[0].focused);
    app.click(".composer-stickers").unwrap();
    is_on(&mut app, CELLS, 0);
    press(Key::ENTER);
    app.wait_until(PICKER, <[Node]>::is_empty);
    app.wait_until(COMPOSER, |field| field[0].focused);
    picture(&mut app, "sticker-sent.png");
    app.wait_until(".sticker-open", |stickers| !stickers.is_empty());
    app.click(".composer-stickers").unwrap();
    app.wait_until(TITLE, |title| texts(title) == ["Recent"]);
    app.wait_until(CELLS, |cells| cells.len() == 1);
}

fn begin(app: &mut App<'_>) {
    app.click(".composer-more").unwrap();
    let poll = item(app, "Poll");
    app.click_on(&poll, Button::Left).unwrap();
    app.wait_until(".poll-ask .input", |question| question[0].focused);
}

#[test]
fn a_poll_is_written_put_right_and_sent() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let press = |key| display.key(key, Modifiers::NONE).unwrap();
    let send = || display.key(Key::ENTER, Modifiers::CTRL).unwrap();
    open(&mut app, "Book Nook");
    begin(&mut app);
    assert!(!app.wait_for(SEND).enabled);
    assert_eq!(app.find(OPTIONS).unwrap().len(), 2);
    display.type_text("Which one next?").unwrap();
    app.wait_until(SEND, |send| send[0].enabled);
    // From line to line, and the lines grow.
    press(Key::ENTER);
    is_on(&mut app, OPTIONS, 0);
    display.type_text("Dune").unwrap();
    send();
    app.wait_until(".poll-error", |error| {
        texts(error) == ["Poll requires at least 2 options"]
    });
    is_on(&mut app, OPTIONS, 1);
    picture(&mut app, "poll-problem.png");
    display.type_text("x").unwrap();
    app.wait_until(OPTIONS, |options| options.len() == 3);
    app.wait_until(".poll-error", <[Node]>::is_empty);
    press(Key::ENTER);
    is_on(&mut app, OPTIONS, 2);
    display.type_text("Emma").unwrap();
    app.wait_until(OPTIONS, |options| options.len() == 4);
    // One that is emptied goes, and the focus stays in its place.
    let second = app.find(OPTIONS).unwrap().remove(1);
    app.click_on(&second, Button::Left).unwrap();
    is_on(&mut app, OPTIONS, 1);
    press(Key::BACKSPACE);
    let shown = |options: &[Node]| texts(options) == ["Dune", "Emma", ""];
    app.wait_until(OPTIONS, shown);
    is_on(&mut app, OPTIONS, 1);
    picture(&mut app, "poll-new.png");
    // It waits for the user to come back.
    press(Key::ESCAPE);
    app.wait_until(".modal", <[Node]>::is_empty);
    app.wait_until(COMPOSER, |field| field[0].focused);
    begin(&mut app);
    app.wait_until(OPTIONS, shown);
    app.click(".switch-row").unwrap();
    app.click(SEND).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    app.wait_until(COMPOSER, |field| field[0].focused);
    app.wait_until(".poll-choice", |choices| choices.len() == 2);
    picture(&mut app, "poll-sent.png");
}

#[test]
fn a_question_is_cut_where_it_gets_too_long() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Book Nook");
    begin(&mut app);
    display.type_text(&"ab".repeat(52)).unwrap();
    let question = ".poll-ask .input";
    let whole = "ab".repeat(50);
    app.wait_until(question, |q| q[0].text.as_deref() == Some(&*whole));
    app.wait_until(".poll-ask .hint", |hint| {
        texts(hint) == ["0 characters left"]
    });
    assert!(app.wait_for(question).focused);
    // A chat with one person has no polls.
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    open(&mut app, "Rafferty Obi");
    app.click(".composer-more").unwrap();
    item(&mut app, "Upload a file");
    let labels = app.find(".menu-item").unwrap();
    assert_eq!(labels.len(), 1);
}

/// The message there gets its bar then, and the pointer leaves both at once.
#[test]
fn a_dialog_closes_over_a_message_that_the_pointer_is_on() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Book Nook");
    begin(&mut app);
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    app.wait_until(COMPOSER, |field| field[0].focused);
    app.wait_until(".sd-hover-bar", |bars| bars.len() == 1);
    open(&mut app, "Rafferty Obi");
}
