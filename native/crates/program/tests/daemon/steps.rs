//! What the user does in these journeys, and what they see of it.

use std::thread::sleep;
use std::time::Duration;

use snowdrop_journey::{App, Button, Key, Modifiers, Node};

use crate::common::{ROW, key, texts};
use crate::world::Contact;

pub const TITLES: &str = ".sd-conversation-row .title";
pub const COMPOSER: &str = ".composer-text";
pub const WORDS: &str = ".sd-message-body .words";
pub const LINES: &str = ".sd-system-message .system-text";

/// What a number has in common with how it is written.
pub fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

fn says(text: &str) -> impl Fn(&Node) -> bool {
    move |node| node.text.as_deref().is_some_and(|all| all.contains(text))
}

/// The row whose title is like this, once there is one.
#[track_caller]
pub fn row(app: &mut App<'_>, is_it: impl Fn(&str) -> bool) -> Node {
    let place = |titles: &[Node]| {
        let mut titles = titles.iter().map(|title| title.text.as_deref());
        titles.position(|title| title.is_some_and(&is_it))
    };
    let titles = app.wait_until(TITLES, |titles| place(titles).is_some());
    let at = place(&titles).unwrap();
    app.find(ROW).unwrap().swap_remove(at)
}

/// Someone without a name has their number for a title.
#[track_caller]
pub fn row_of(app: &mut App<'_>, who: &Contact) -> Node {
    row(app, |title| digits(title) == digits(&who.number))
}

#[track_caller]
pub fn open_chat(app: &mut App<'_>, who: &Contact) {
    let row = row_of(app, who);
    app.click_on(&row, Button::Left).unwrap();
    app.wait_for(COMPOSER);
}

#[track_caller]
pub fn open_titled(app: &mut App<'_>, title: &str) {
    let row = row(app, |one| one == title);
    app.click_on(&row, Button::Left).unwrap();
    app.wait_for(COMPOSER);
}

/// Waits until this is in the open chat, once.
#[track_caller]
pub fn shows(app: &mut App<'_>, text: &str) -> Node {
    let is_it = says(text);
    let all = app.wait_until(WORDS, |all| {
        all.iter().filter(|one| is_it(one)).count() == 1
    });
    all.into_iter().find(is_it).unwrap()
}

#[track_caller]
pub fn shows_no(app: &mut App<'_>, text: &str) {
    app.wait_until(WORDS, |all| !all.iter().any(says(text)));
}

/// Waits until a line in the open chat tells this.
#[track_caller]
pub fn tells(app: &mut App<'_>, what: &str) {
    app.wait_until(LINES, |all| all.iter().any(says(what)));
}

#[track_caller]
pub fn write(app: &mut App<'_>, text: &str) {
    app.click(COMPOSER).unwrap();
    app.wait_until(COMPOSER, |all| all.first().is_some_and(|one| one.focused));
    app.display.type_text(text).unwrap();
    app.wait_until(COMPOSER, |all| all.first().is_some_and(says(text)));
}

/// Writes this, and waits until it is on its way.
#[track_caller]
pub fn send(app: &mut App<'_>, text: &str) {
    write(app, text);
    key(app, Key::ENTER);
    shows(app, text);
    app.wait_until(".message-row.data-pending", <[Node]>::is_empty);
}

/// Waits until the open chat is on screen and its messages are read, as those of all others are.
#[track_caller]
pub fn is_read(app: &mut App<'_>) {
    app.wait_until(".sd-conversation-row.data-unread", <[Node]>::is_empty);
}

/// Goes from the composer to the message that is `back` before the last one.
#[track_caller]
pub fn go_to(app: &mut App<'_>, back: usize) {
    app.click(COMPOSER).unwrap();
    is_read(app);
    key(app, Key::ESCAPE);
    for step in 0..=back {
        app.wait_until(".message-row", |rows| {
            let at = rows.iter().rposition(|row| row.focused);
            at.is_some_and(|at| rows.len() - 1 - at == step)
        });
        if step < back {
            key(app, Key::UP);
        }
    }
}

/// Opens the menu of the row or message that has the keyboard, and chooses this.
#[track_caller]
pub fn choose(app: &mut App<'_>, label: &str) {
    let labels = app.wait_until(".menu-item .text", |all| texts(all).contains(&label));
    let item = labels.iter().find(|one| one.text.as_deref() == Some(label));
    app.click_on(item.unwrap(), Button::Left).unwrap();
}

/// Waits until a photo was read, where there was none. Until then there is no saving.
#[track_caller]
pub fn photo_is_picked(app: &mut App<'_>) {
    app.wait_until(".photo-actions .", |all| {
        texts(all).contains(&"Change photo")
    });
}

/// Presses the button of the open dialog that says so.
#[track_caller]
pub fn answer(app: &mut App<'_>, label: &str) {
    let is_it = |one: &&Node| one.text.as_deref() == Some(label) && one.enabled;
    let selector = ".modal .button .";
    let all = app.wait_until(selector, |all| all.iter().any(|one| is_it(&one)));
    app.click_on(all.iter().find(is_it).unwrap(), Button::Left)
        .unwrap();
}

#[track_caller]
pub fn closed(app: &mut App<'_>) {
    app.wait_until(".modal", <[Node]>::is_empty);
}

pub fn select_all(app: &App<'_>) {
    app.display.key('a', Modifiers::CTRL).unwrap();
}

/// Reads the open chat from its end up, until there are `count` messages with words.
#[track_caller]
pub fn all_of(app: &mut App<'_>, count: usize) -> Vec<String> {
    let words = |all: &[Node]| -> Vec<String> {
        let texts = texts(all).into_iter();
        texts.map(str::to_owned).collect()
    };
    app.hover(".sd-message-pane").unwrap();
    let mut read = words(&app.find(WORDS).unwrap());
    // Only what is near the view is there.
    for _ in 0..60 {
        if read.len() >= count {
            break;
        }
        app.display.scroll(-3).unwrap();
        sleep(Duration::from_millis(30));
        let mut now = words(&app.find(WORDS).unwrap());
        let known = now.iter().position(|text| Some(text) == read.first());
        now.truncate(known.expect("a step is shorter than what is seen"));
        read.splice(0..0, now);
    }
    read
}
