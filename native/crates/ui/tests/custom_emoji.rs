//! Custom emoji: their pictures in messages, and the user's own.
#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo_with, enter_message, item, nth, open, picture, tab_to, texts};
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
    tab_to(&mut app, TAKE, nth(2, |one| one.focused));
    app.display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".emoji-card .button", |all| {
        all.len() == 1 && all[0].focused
    });
    app.display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(TAKE, nth(2, |one| one.focused));
}

const FIELD: &str = ".composer-text";
const OWN: &str = ".own-emoji-one";

/// Goes to the user's own emoji in the picker.
fn own_emoji(app: &mut snowdrop_journey::App<'_>) {
    app.click(".composer-emoji").unwrap();
    let modes = app.wait_until(".emoji-modes .button", |modes| {
        modes.len() == 2 && modes[1].height > 1.0
    });
    app.click_on(&modes[1], Button::Left).unwrap();
    app.wait_until(OWN, |all| all.len() == 2 && all[1].height > 1.0);
}

#[test]
fn ones_own_emoji_are_in_the_picker() {
    let display = Display::start(1024, 768).unwrap();
    let mut app = demo_with(&display, &["emoji"]);
    open(&mut app, "Lucía Fenwick");
    own_emoji(&mut app);
    app.wait_until(".own-emoji-one .image.data-shown", |all| all.len() == 1);
    picture(&mut app, "own-emoji.png");
    // No larger than its place, nor the page than the picker is without it.
    let images = app.find(".own-emoji-one .image").unwrap();
    assert!((images[0].width - 36.0 * 0.9).abs() < 2.0);
    let search = app.find(".sd-own-emoji-search").unwrap();
    assert!(search[0].width < 352.0 * 0.9);
    app.click(".sd-own-emoji-search").unwrap();
    app.display.type_text("shr").unwrap();
    let left = app.wait_until(OWN, |all| all.len() == 1);
    app.click_on(&left[0], Button::Left).unwrap();
    app.wait_until(".emoji-picker", <[_]>::is_empty);
    app.wait_until(FIELD, |field| {
        texts(field) == ["¯\\_(ツ)_/¯ "] && field[0].focused
    });
}

#[test]
fn an_emoji_is_added_and_removed_in_the_picker() {
    let display = Display::start(1024, 768).unwrap();
    let mut app = demo_with(&display, &["emoji"]);
    open(&mut app, "Lucía Fenwick");
    own_emoji(&mut app);
    app.click(".sd-own-emoji-name").unwrap();
    app.display.type_text("Sun").unwrap();
    let add = ".sd-own-emoji-add";
    app.wait_until(add, |add| add.len() == 1 && add[0].enabled);
    app.click(add).unwrap();
    app.wait_until(OWN, |all| all.len() == 3);
    // A name that is there is refused.
    app.click(".sd-own-emoji-name").unwrap();
    app.display.type_text("sun").unwrap();
    app.wait_until(add, nth(0, |one| one.enabled));
    app.click(add).unwrap();
    let taken = "That name is already in your collection. Choose another.";
    app.wait_until(".own-emoji-error", |error| texts(error) == [taken]);
    // Another as text, which has a field of its own.
    let kinds = app.find(".segment").unwrap();
    app.click_on(&kinds[1], Button::Left).unwrap();
    app.wait_until(".own-emoji-error", <[_]>::is_empty);
    app.wait_until(add, nth(0, |one| !one.enabled));
    app.click(".sd-own-emoji-name").unwrap();
    app.display.type_text("ny").unwrap();
    let text = ".sd-own-emoji-text";
    app.click(text).unwrap();
    app.display.type_text("(:").unwrap();
    app.wait_until(add, nth(0, |one| one.enabled));
    picture(&mut app, "own-emoji-text.png");
    app.click(add).unwrap();
    app.wait_until(OWN, |all| all.len() == 4);

    app.click(".sd-own-emoji-manage").unwrap();
    let remove = ".own-emoji-remove";
    let all = app.wait_until(remove, |all| all.len() == 4 && all[3].width > 1.0);
    app.click_on(&all[0], Button::Left).unwrap();
    // It asks, and starts on the answer that changes nothing.
    let answers = ".own-emoji-question .button";
    app.wait_until(answers, |answers| answers.len() == 2 && answers[0].focused);
    picture(&mut app, "own-emoji-remove.png");
    app.display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    let all = app.wait_until(remove, |all| all.len() == 4 && all[0].focused);
    app.click_on(&all[0], Button::Left).unwrap();
    let answers = app.wait_until(answers, |answers| answers.len() == 2 && answers[0].focused);
    app.click_on(&answers[1], Button::Left).unwrap();
    app.wait_until(remove, |all| all.len() == 3);
    app.wait_until(".sd-own-emoji-search", nth(0, |one| one.focused));
}

#[test]
fn ones_own_emoji_are_offered_with_their_pictures() {
    let display = Display::start(1024, 768).unwrap();
    let mut app = demo_with(&display, &["emoji"]);
    open(&mut app, "Lucía Fenwick");
    app.click(FIELD).unwrap();
    app.display.type_text(":wav").unwrap();
    app.wait_until(".suggestion .image.data-shown", |images| {
        images.len() == 1 && (images[0].width - 20.0 * 0.9).abs() < 2.0
    });
    picture(&mut app, "suggested-emoji.png");
    app.display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(FIELD, |field| texts(field) == [":wave:"]);
}

#[test]
fn a_removed_emoji_stays_in_the_messages_it_was_sent_in() {
    let display = Display::start(1024, 768).unwrap();
    let mut app = demo_with(&display, &["emoji"]);
    open(&mut app, "Lucía Fenwick");
    let before = app.wait_until(EMOJI, |all| all.len() == 5).len();
    app.click(FIELD).unwrap();
    app.display.type_text(":wave: hello").unwrap();
    app.display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(EMOJI, |all| all.len() == before + 1);
    own_emoji(&mut app);
    app.click(".sd-own-emoji-manage").unwrap();
    let remove = ".own-emoji-remove";
    let shown = app.wait_until(remove, |all| all.len() == 2 && all[1].width > 1.0);
    for (left, one) in [(1, 0), (0, 0)] {
        let all = app.find(remove).unwrap();
        app.click_on(&all[one], Button::Left).unwrap();
        let answers = app.wait_until(".own-emoji-question .button", |answers| {
            answers.len() == 2 && answers[0].focused
        });
        app.click_on(&answers[1], Button::Left).unwrap();
        app.wait_until(remove, |all| all.len() == left);
    }
    assert_eq!(shown.len(), 2);
    app.display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".emoji-picker", <[_]>::is_empty);
    assert_eq!(app.find(EMOJI).unwrap().len(), before + 1);
}
