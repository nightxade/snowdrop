//! Safety numbers on the demo account, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TITLE: &str = ".modal-header .title";
const STATE: &str = ".safety-card .hint";
const CHANGE: &str = ".safety-card .button";

fn focused(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| node.focused)
}

fn titled(app: &mut App<'_>, title: &str) {
    app.wait_until(TITLE, |titles| texts(titles) == [title]);
}

fn says(app: &mut App<'_>, selector: &str, what: &str) {
    app.wait_until(selector, |nodes| texts(nodes) == [what]);
}

fn key(app: &App<'_>, key: Key) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

#[test]
fn a_number_is_compared_and_marked() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Ines Okafor");
    app.click(".chat-title").unwrap();
    let words = app.wait_until(".about-chat .button .", |all| {
        texts(all).contains(&"View safety number")
    });
    let view = words
        .iter()
        .find(|node| node.text.as_deref() == Some("View safety number"));
    app.click_on(view.unwrap(), Button::Left).unwrap();
    titled(&mut app, "Verify Safety Number");
    app.wait_until(".safety-digits .", |all| texts(all).len() == 12);
    app.wait_for(".safety-card .qr");
    // The button came after the dialog, and has the keyboard.
    app.wait_until(CHANGE, focused);
    says(&mut app, STATE, "Not verified");
    picture(&mut app, "safety-number.png");
    let blocks = app.find(".safety-block").unwrap();
    let beside = blocks.iter().filter(|b| (b.y - blocks[0].y).abs() < 1.0);
    assert_eq!(beside.count(), 4);
    key(&app, Key::ENTER);
    says(&mut app, STATE, "Verified");
    app.wait_until(CHANGE, focused);
    picture(&mut app, "safety-verified.png");
    key(&app, Key::ESCAPE);
    app.wait_until(".modal", <[Node]>::is_empty);
}

#[test]
fn a_message_that_was_held_back_is_sent_after_a_look() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Annika Moreau");
    app.click(".composer-text").unwrap();
    app.wait_until(".composer-text", focused);
    display.type_text("see you soon").unwrap();
    key(&app, Key::ENTER);
    titled(&mut app, "Safety Number Changes");
    app.wait_until(".modal-footer .button.ghost", focused);
    says(&mut app, ".safety-name", "Annika Moreau");
    says(&mut app, ".modal-footer .button.primary .", "Send anyway");
    picture(&mut app, "safety-changed.png");
    let look = ".safety-person .button";
    app.click(look).unwrap();
    titled(&mut app, "Verify Safety Number");
    app.wait_until(CHANGE, focused);
    says(&mut app, STATE, "Not approved yet");
    picture(&mut app, "safety-unapproved.png");
    key(&app, Key::ENTER);
    says(&mut app, STATE, "Verified");
    // Back to the others, and to the button that led here.
    key(&app, Key::ESCAPE);
    titled(&mut app, "Safety Number Changes");
    app.wait_until(look, focused);
    says(&mut app, ".modal-footer .button.primary .", "Send");
    app.click(".modal-footer .button.primary").unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    app.wait_until(".sd-message-body .words", |all| {
        texts(all).contains(&"see you soon")
    });
    app.wait_until(".message-row .unsent", <[Node]>::is_empty);
    picture(&mut app, "safety-sent.png");
}
