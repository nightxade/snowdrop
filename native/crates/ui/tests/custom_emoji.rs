//! Custom emoji: their pictures in messages, and the user's own.
#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo_with, enter_message, item, open, picture, tab_to, texts};
use snowdrop_journey::{Button, Display, Key, Modifiers};

const EMOJI: &str = ".message-row .body .custom-emoji .image";

#[test]
fn the_names_of_emoji_are_pictures() {
    let display = Display::start(1024, 768).unwrap();
    let mut app = demo_with(&display, &["emoji"]);
    open(&mut app, "Lucía Fenwick");
    // Two in the first message, two in the second, none for what is hidden, and the user's own.
    let all = app.wait_until(EMOJI, |all| {
        all.len() == 5 && all.iter().all(|one| one.height > 1.0)
    });
    picture(&mut app, "custom-emoji.png");
    assert!((all[0].width - all[0].height).abs() < 1.0);
    assert!((all[0].y - all[1].y).abs() < 1.0);
    assert!(all[2].width > 2.0 * all[0].width, "alone they are large");
    let spoiler = app.wait_for(".message-row .spoiler.covered");
    app.click_on(&spoiler, Button::Left).unwrap();
    app.wait_until(EMOJI, |all| all.len() == 6);
    let after = app.find(EMOJI).unwrap();
    let moved = (after[5].y - all[4].y).abs();
    assert!(moved < 1.0, "nothing moves when it is uncovered");
}

#[test]
fn a_strangers_emoji_stay_names() {
    let display = Display::start(1024, 768).unwrap();
    let mut app = demo_with(&display, &["emoji"]);
    open(&mut app, "Marlowe Quist");
    assert!(app.find(EMOJI).unwrap().is_empty());
    picture(&mut app, "custom-emoji-held.png");
}

/// The pictures of others are buttons.
const TAKE: &str = ".message-row .custom-emoji-open";

#[test]
fn someone_elses_emoji_goes_into_the_collection() {
    let display = Display::start(1024, 768).unwrap();
    let mut app = demo_with(&display, &["emoji"]);
    open(&mut app, "Lucía Fenwick");
    let all = app.wait_until(TAKE, |all| all.len() == 4 && all[3].height > 1.0);
    app.click_on(&all[0], Button::Left).unwrap();
    app.wait_until(".emoji-card .button", |all| {
        all.len() == 1 && all[0].focused
    });
    picture(&mut app, "emoji-card.png");
    app.display.key(Key::ENTER, Modifiers::NONE).unwrap();
    let done = ".emoji-card-done .";
    let added = ["Added. Type :party: to use it."];
    app.wait_until(done, |says| texts(says) == added);
    // The button went, and the focus is still in the card.
    app.wait_until(".emoji-card", |card| card.len() == 1 && card[0].focused);
    app.display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".emoji-card", <[_]>::is_empty);
    // The other one is the picture that is there as "wave", which the card says.
    let all = app.find(TAKE).unwrap();
    app.click_on(&all[3], Button::Left).unwrap();
    app.wait_until(done, |says| {
        texts(says) == ["Already in your emoji as :wave:"]
    });
}

#[test]
fn the_menu_of_a_message_takes_an_emoji_too() {
    let display = Display::start(1024, 768).unwrap();
    let mut app = demo_with(&display, &["emoji", "taken-name"]);
    open(&mut app, "Lucía Fenwick");
    let all = app.wait_until(TAKE, |all| all.len() == 4 && all[3].height > 1.0);
    app.click_on(&all[0], Button::Right).unwrap();
    let submenu = item(&mut app, "Add to my emoji");
    app.hover_on(&submenu).unwrap();
    let party = item(&mut app, ":party:");
    app.click_on(&party, Button::Left).unwrap();
    // Another one has the name already.
    let name = ".modal .emoji-card .input";
    app.wait_until(name, |name| name.len() == 1 && name[0].focused);
    picture(&mut app, "emoji-rename.png");
    app.display.key('a', Modifiers::CTRL).unwrap();
    app.display.type_text("wave").unwrap();
    let hint = ".emoji-card .hint.data-error";
    let taken = "That name is already in your collection. Choose another.";
    app.wait_until(hint, |hint| texts(hint) == [taken]);
    app.display.type_text("s").unwrap();
    app.wait_until(hint, <[_]>::is_empty);
    app.display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".modal .emoji-card-done .", |says| {
        texts(says) == ["Added. Type :waves: to use it."]
    });
    app.display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[_]>::is_empty);
}

#[test]
fn an_emoji_in_a_message_is_reached_with_the_keys() {
    let display = Display::start(1024, 768).unwrap();
    let mut app = demo_with(&display, &["emoji"]);
    open(&mut app, "Lucía Fenwick");
    app.wait_until(TAKE, |all| all.len() == 4 && all[3].height > 1.0);
    // Beside the text of the message with the large ones.
    let rows = app.find(".message-row").unwrap();
    let large = &app.find(TAKE).unwrap()[2];
    let row = rows
        .iter()
        .find(|row| row.y <= large.y && large.y < row.y + row.height);
    app.click_on(row.unwrap(), Button::Left).unwrap();
    app.wait_until(".message-row.data-current", |rows| {
        rows.iter().any(|row| row.focused)
    });
    enter_message(&mut app);
    tab_to(&mut app, TAKE, |all| all[2].focused);
    app.display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".emoji-card .button", |all| {
        all.len() == 1 && all[0].focused
    });
    app.display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(TAKE, |all| all[2].focused);
}
