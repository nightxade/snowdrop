//! Starting a chat in the demo, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{OPEN_ROW, closed, demo, demo_with, key, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const FIELD: &str = ".palette-input";
const TITLE: &str = ".palette-item .title";
const HEADING: &str = ".palette-heading";

fn begin(app: &mut App<'_>) {
    app.display.key('n', Modifiers::CTRL).unwrap();
    app.wait_until(FIELD, |fields| fields.iter().any(|field| field.focused));
}

fn writes(app: &mut App<'_>) {
    app.wait_until(".composer-text", |fields| {
        fields.iter().any(|field| field.focused)
    });
}

#[test]
fn a_contact_is_found_and_written_to() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    begin(&mut app);
    picture(&mut app, "new-message.png");
    app.wait_until(HEADING, |all| {
        texts(all).starts_with(&["Group", "Contacts"])
    });
    picture(&mut app, "new-message.png");
    // The second heading keeps away from what is above it.
    let row = app.wait_for(".palette-item.data-selected");
    let headings = app.find(HEADING).unwrap();
    let above = |heading: &Node| heading.y - (row.y + row.height);
    assert!(above(&headings[1]) > 11.0, "{headings:?} below {row:?}");
    display.type_text("annika").unwrap();
    app.wait_until(TITLE, |all| texts(all) == ["Annika Moreau"]);
    key(&app, Key::ENTER);
    closed(&mut app);
    app.wait_until(OPEN_ROW, |rows| texts(rows) == ["Annika Moreau"]);
    writes(&mut app);
}

#[test]
fn a_stranger_is_looked_up_and_written_to() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["slow"]);
    app.click(".new-message").unwrap();
    app.wait_until(FIELD, |fields| fields.iter().any(|field| field.focused));
    display.type_text("+44 20 7123 4567").unwrap();
    app.wait_until(HEADING, |all| texts(all) == ["Find by phone number"]);
    key(&app, Key::ENTER);
    app.wait_until(".palette-notice.data-error", |all| all.len() == 1);
    picture(&mut app, "new-message-refused.png");
    let field = app.find(FIELD).unwrap();
    assert!(field[0].focused);
    display.key('a', Modifiers::CTRL).unwrap();
    display.type_text("+1 202 555 0194").unwrap();
    app.wait_until(".palette-notice.data-error", <[Node]>::is_empty);
    let line = app.wait_until(TITLE, |all| texts(all) == ["+1 202 555 0194"]);
    app.click_on(&line[0], Button::Left).unwrap();
    closed(&mut app);
    app.wait_until(OPEN_ROW, |rows| texts(rows) == ["+12025550194"]);
    writes(&mut app);
    picture(&mut app, "new-message-begun.png");
}

#[test]
fn escape_changes_nothing() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    begin(&mut app);
    display.type_text("zzzzqq").unwrap();
    app.wait_until(".palette-nothing", |all| {
        texts(all) == ["No contacts match “zzzzqq”."]
    });
    key(&app, Key::ESCAPE);
    closed(&mut app);
    assert!(app.find(OPEN_ROW).unwrap().is_empty());
}
