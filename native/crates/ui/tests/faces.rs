//! The pictures of people and groups, and whose stay hidden.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{ROW, demo_with, item, open, picture, row, scroll_until, tab_to, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const SHOWN: &str = ".avatar .image.data-shown";
const VEIL: &str = ".avatar-veil";

fn is_in(part: &Node, whole: &Node) -> bool {
    let middle = (part.x + part.width / 2.0, part.y + part.height / 2.0);
    (whole.x..whole.x + whole.width).contains(&middle.0)
        && (whole.y..whole.y + whole.height).contains(&middle.1)
}

/// The titles of the chats in the sidebar that have a picture, or have none.
fn titles(app: &mut App<'_>, with_picture: bool) -> Vec<String> {
    let rows = app.find(ROW).unwrap();
    let faces = app.find(&format!("{ROW} {SHOWN}")).unwrap();
    let titles = app.find(&format!("{ROW} .title")).unwrap();
    let rows = rows
        .iter()
        .filter(|row| faces.iter().any(|face| is_in(face, row)) == with_picture);
    let title = |row: &Node| titles.iter().find(|t| is_in(t, row))?.text.clone();
    rows.filter_map(title).collect()
}

#[test]
fn those_the_user_knows_have_their_picture_in_the_sidebar() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = demo_with(&display, &["faces"]);
    let rows = app.find(ROW).unwrap().len();
    // All but someone without one and the two that ask to write to the user.
    app.wait_until(&format!("{ROW} {SHOWN}"), |shown| shown.len() == rows - 3);
    let without = titles(&mut app, false);
    let expected = ["Annika Moreau", "Marlowe Quist", "Thursday Wheel Club"];
    assert_eq!(without, expected);
    assert!(titles(&mut app, true).contains(&"Allotment Plot 14".to_owned()));
    // The initials are there only where there is no picture.
    let initials = app.find(&format!("{ROW} .avatar .")).unwrap();
    assert_eq!(texts(&initials), ["AM", "MQ", "TC"]);
    open(&mut app, "Book Nook");
    app.wait_until(&format!(".message-row {SHOWN}"), |all| !all.is_empty());
    picture(&mut app, "faces.png");
}

#[test]
fn a_strangers_picture_is_shown_on_request() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["faces"]);
    open(&mut app, "Marlowe Quist");
    // Above the first message, and beside the question.
    app.wait_until(VEIL, |veils| veils.len() == 2);
    assert!(titles(&mut app, false).contains(&"Marlowe Quist".to_owned()));
    picture(&mut app, "faces-veiled.png");
    tab_to(&mut app, ".request-bar .avatar-veil", |veil| {
        veil.iter().any(|veil| veil.focused)
    });
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(VEIL, <[Node]>::is_empty);
    app.wait_until(&format!(".request-bar {SHOWN}"), |shown| shown.len() == 1);
    app.wait_until(&format!(".intro {SHOWN}"), |shown| shown.len() == 1);
    assert!(titles(&mut app, true).contains(&"Marlowe Quist".to_owned()));
    // The keyboard goes on to what is beside it.
    app.wait_until(".request-bar .", |parts| parts.iter().any(|p| p.focused));
    picture(&mut app, "faces-revealed.png");
}

#[test]
fn without_pictures_in_chats_there_are_none_among_the_messages() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["faces", "no-faces"]);
    open(&mut app, "Book Nook");
    app.wait_until(".message-name", |names| !names.is_empty());
    assert!(app.find(".sd-message-pane .avatar").unwrap().is_empty());
    assert!(app.find(".quote-connector").unwrap().is_empty());
    app.wait_until(&format!("{ROW} {SHOWN}"), |shown| !shown.is_empty());
    picture(&mut app, "faces-none.png");
}

#[test]
fn a_picture_far_down_a_list_waits_until_it_is_scrolled_to() {
    let display = Display::start(1000, 700).unwrap();
    let mut app = demo_with(&display, &["faces"]);
    let tile = app.find(".rail-item.hue .tile").unwrap().swap_remove(0);
    app.click_on(&tile, Button::Right).unwrap();
    let edit = item(&mut app, "Edit space");
    app.click_on(&edit, Button::Left).unwrap();
    let shown = format!(".check-row {SHOWN}");
    let first = app.wait_until(&shown, |shown| !shown.is_empty())[0].clone();
    picture(&mut app, "faces-checklist.png");
    let of = |app: &mut App<'_>| app.find(".check-row .avatar").unwrap().len();
    let all = of(&mut app);
    assert!(app.find(&shown).unwrap().len() < all - 3);
    app.hover_on(&first).unwrap();
    // The requests and the one without never have one.
    scroll_until(&mut app, 3, &shown, |shown| shown.len() >= all - 3);
}

#[test]
fn a_row_keeps_its_picture_when_the_chat_is_opened() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["faces"]);
    let first = row(&mut app, "Lucía Fenwick");
    app.click_on(&first, Button::Left).unwrap();
    // In the header there is no wait: it is known by now.
    app.wait_until(&format!(".sd-chat-header {SHOWN}"), |shown| {
        shown.len() == 1
    });
    assert!(titles(&mut app, true).contains(&"Lucía Fenwick".to_owned()));
}
