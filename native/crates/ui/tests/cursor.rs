//! The cursor over what can be clicked: a hand, as in a browser.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{ITEM, WORDS, demo, open, row};
use snowdrop_journey::{App, Button, Display, Node};

fn has_a_hand(app: &mut App<'_>, selector: &str) {
    let first = &app.find(selector).unwrap()[0];
    app.hover_on(first).unwrap();
    app.wait_until(selector, |nodes| is_hand(&nodes[..1]));
}

fn is_hand(nodes: &[Node]) -> bool {
    nodes
        .iter()
        .any(|node| node.cursor.as_deref() == Some("pointer"))
}

#[test]
fn what_can_be_clicked_has_a_hand() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    let chat = row(&mut app, "Lucía Fenwick");
    app.hover_on(&chat).unwrap();
    app.wait_until(".chat-row", is_hand);
    has_a_hand(&mut app, ".rail-item .tile");
    // In a popover, which is a surface of its own.
    let words = app.find(WORDS).unwrap();
    app.click_on(words.last().unwrap(), Button::Right).unwrap();
    app.wait_until(ITEM, |items| !items.is_empty());
    has_a_hand(&mut app, ITEM);
}
