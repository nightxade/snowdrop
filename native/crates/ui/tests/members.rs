//! The members of a group and their cards on the demo account, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, enter_message, first_space, item, nth, open, picture, tab_to, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const MEMBER: &str = ".members .member";
const NAMES: &str = ".members .member-name";
const CARD: &str = ".profile";
const NAME: &str = ".profile-name";
const TITLE: &str = ".chat-title-text";

fn gone(app: &mut App<'_>, selector: &str) {
    app.wait_until(selector, <[Node]>::is_empty);
}

/// The group everything here is about.
fn group(display: &Display) -> App<'_> {
    let mut app = demo(display);
    open(&mut app, "Book Nook");
    app.wait_until(NAMES, |names| names.len() == 5);
    app
}

fn press(app: &mut App<'_>, at: usize, button: Button) {
    let row = app.find(MEMBER).unwrap().swap_remove(at);
    app.click_on(&row, button).unwrap();
}

fn focused(app: &mut App<'_>, at: usize) {
    app.wait_until(MEMBER, nth(at, |one| one.focused));
}

/// A member who is not the user, and where they are.
fn someone(app: &mut App<'_>) -> (usize, String) {
    let names = app.find(NAMES).unwrap();
    let names = texts(&names);
    let at = names.iter().position(|name| !name.ends_with("(you)"));
    (at.unwrap(), names[at.unwrap()].to_owned())
}

#[test]
fn the_list_goes_and_comes_back() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = group(&display);
    let headings = app.find(".members-heading").unwrap();
    assert_eq!(headings.len(), 2);
    picture(&mut app, "members.png");
    app.click(".sd-member-toggle").unwrap();
    gone(&mut app, ".members");
    let held = Modifiers::CTRL | Modifiers::SHIFT;
    display.key('m', held).unwrap();
    app.wait_for(".members");
    // With the keyboard in it, that goes to the button when it closes.
    press(&mut app, 0, Button::Left);
    app.wait_for(CARD);
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    gone(&mut app, CARD);
    focused(&mut app, 0);
    display.key('m', held).unwrap();
    gone(&mut app, ".members");
    app.wait_until(".sd-member-toggle", nth(0, |one| one.focused));
    // It stays closed for the next group, and a person has none.
    open(&mut app, "Lucía Fenwick");
    gone(&mut app, ".sd-member-toggle");
}

#[test]
fn the_keyboard_goes_from_member_to_member() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = group(&display);
    press(&mut app, 0, Button::Left);
    app.wait_for(CARD);
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    gone(&mut app, CARD);
    display.key(Key::DOWN, Modifiers::NONE).unwrap();
    focused(&mut app, 1);
    display.key(Key::END, Modifiers::NONE).unwrap();
    focused(&mut app, 4);
    let last = app.find(NAMES).unwrap().pop().unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    let name = app.wait_for(NAME).text.unwrap();
    assert!(last.text.unwrap().starts_with(&name));
    picture(&mut app, "profile.png");
}

#[test]
fn a_message_goes_to_the_chat_with_them() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = group(&display);
    let (at, name) = someone(&mut app);
    press(&mut app, at, Button::Left);
    // Its first button has the focus.
    app.wait_until(".profile .button", nth(0, |one| one.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    gone(&mut app, CARD);
    app.wait_until(TITLE, |title| texts(title) == [name.as_str()]);
    app.wait_until(".message-row", |rows| rows.iter().any(|row| row.focused));
    gone(&mut app, ".members");
}

#[test]
fn a_note_is_kept_on_someone() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = group(&display);
    let (at, _) = someone(&mut app);
    press(&mut app, at, Button::Right);
    let profile = item(&mut app, "Profile");
    picture(&mut app, "member-menu.png");
    app.click_on(&profile, Button::Left).unwrap();
    app.wait_until(".profile .button", nth(0, |one| one.focused));
    app.click(".profile-note").unwrap();
    app.wait_until(".profile-note", nth(0, |one| one.focused));
    display.type_text("owes me a book").unwrap();
    gone(&mut app, ".profile-note-empty");
    picture(&mut app, "profile-note.png");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    gone(&mut app, CARD);
    // It is there again.
    focused(&mut app, at);
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".profile-note", |note| texts(note) == ["owes me a book"]);
    assert!(app.find(".profile-note-empty").unwrap().is_empty());
}

#[test]
fn a_name_in_the_chat_shows_who_it_is() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = group(&display);
    let name = app
        .wait_until(".message-name", |all| all.len() > 1)
        .pop()
        .unwrap();
    let says = app.find(".message-name-text").unwrap().pop().unwrap();
    app.click_on(&name, Button::Left).unwrap();
    app.wait_until(NAME, |all| all.len() == 1 && all[0].text == says.text);
    picture(&mut app, "profile-author.png");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    gone(&mut app, CARD);
    let face = app.find(".avatar-button").unwrap().pop().unwrap();
    app.click_on(&face, Button::Left).unwrap();
    app.wait_until(NAME, |all| all.len() == 1 && all[0].text == says.text);
}

#[test]
fn a_mention_shows_who_it_is() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let first = first_space(&mut app).swap_remove(0);
    app.click_on(&first, Button::Left).unwrap();
    let pill = app
        .wait_until(".sd-message-body .mention", |all| !all.is_empty())
        .pop()
        .unwrap();
    app.click_on(&pill, Button::Left).unwrap();
    app.wait_until(NAME, |all| texts(all) == ["Juniper Hale"]);
    // Nobody writes to themselves or blocks themselves: there is only the note.
    assert!(app.find(".profile .button").unwrap().is_empty());
    app.wait_until(".profile-note", nth(0, |one| one.focused));
    picture(&mut app, "profile-self.png");
}

#[test]
fn the_profile_of_an_author_gives_the_focus_back() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Book Nook");
    let names = app.wait_until(".message-name", |all| {
        all.last().is_some_and(|last| last.height > 1.0)
    });
    // Its row, beside the name.
    let name = names.last().unwrap();
    let place = Node {
        x: name.x + name.width + 250.0,
        ..name.clone()
    };
    app.click_on(&place, Button::Left).unwrap();
    app.wait_until(".message-row", |rows| rows.iter().any(|row| row.focused));
    enter_message(&mut app);
    let is_on = |names: &[Node]| names.iter().any(|name| name.focused);
    tab_to(&mut app, ".message-name", is_on);
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".profile .button", |all| {
        all.first().is_some_and(|first| first.focused)
    });
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".message-name", is_on);
}
