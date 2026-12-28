//! The reactions under a message, in the demo, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{demo, open, picture, scroll_until, tab_to, texts, without_members};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const ROW: &str = ".message-row.data-current";

fn is_in(row: &Node, part: &Node) -> bool {
    row.y <= part.y && part.y < row.y + row.height
}

/// The reactions under the message that has the focus: what they are, whose, and their buttons.
fn reactions(app: &mut App<'_>) -> Vec<(String, bool, Node)> {
    let row = app.wait_until(ROW, |rows| rows.len() == 1).swap_remove(0);
    let emoji = app.find(".reaction-emoji").unwrap();
    let pills = app.find(".reaction").unwrap();
    let own = pills.into_iter().zip(emoji);
    own.filter(|(pill, _)| is_in(&row, pill))
        .map(|(pill, emoji)| {
            let mine = pill.classes.iter().any(|class| class == "data-mine");
            (emoji.text.unwrap(), mine, pill)
        })
        .collect()
}

/// Waits until they are these; the user's own has a star.
fn are(app: &mut App<'_>, wanted: &[&str]) -> Vec<Node> {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let now = reactions(app);
        let said: Vec<String> = now
            .iter()
            .map(|(emoji, mine, _)| format!("{emoji}{}", if *mine { "*" } else { "" }))
            .collect();
        if said == wanted {
            return now.into_iter().map(|(_, _, pill)| pill).collect();
        }
        assert!(Instant::now() < end, "{said:?}, not {wanted:?}");
        sleep(Duration::from_millis(20));
    }
}

/// Opens a chat and presses on the message with these words.
fn at_message(app: &mut App<'_>, chat: &str, part: &str) {
    open(app, chat);
    let has = |node: &Node| node.text.as_deref().is_some_and(|text| text.contains(part));
    let words = app.wait_until(".sd-message-body .words", |all| all.iter().any(has));
    app.click_on(words.iter().rfind(|node| has(node)).unwrap(), Button::Left)
        .unwrap();
    app.wait_until(ROW, |rows| rows.iter().any(|row| row.focused));
}

fn press(app: &mut App<'_>, key: Key) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

/// Reacts with one of those a click away: the thumb is the first, the heart the second.
fn react(app: &mut App<'_>, with: usize) {
    let quick = app.wait_until(".quick-reaction", |quick| quick.len() == 3);
    app.click_on(&quick[with], Button::Left).unwrap();
}

#[test]
fn a_reaction_is_given_and_taken_back() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    at_message(&mut app, "Lucía Fenwick", "no rush at all");
    are(&mut app, &[]);
    react(&mut app, 0);
    let pills = are(&mut app, &["👍*"]);
    picture(&mut app, "reaction.png");
    app.click_on(&pills[0], Button::Left).unwrap();
    are(&mut app, &[]);
}

#[test]
fn another_is_picked_beside_it_and_takes_its_place() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    at_message(&mut app, "Lucía Fenwick", "no rush at all");
    react(&mut app, 0);
    let pills = are(&mut app, &["👍*"]);
    let add = app.find(".add-reaction").unwrap();
    let add = add.iter().find(|add| (add.y - pills[0].y).abs() < 2.0);
    app.click_on(add.unwrap(), Button::Left).unwrap();
    app.wait_until(".emoji-search", |s| s.iter().any(|s| s.focused));
    picture(&mut app, "reaction-picker.png");
    display.type_text("orange h").unwrap();
    let is_found = |shown: &[Node]| texts(shown) == ["Orange heart"];
    app.wait_until(".emoji-preview-label", is_found);
    press(&mut app, Key::ENTER);
    are(&mut app, &["🧡*"]);
}

#[test]
fn a_reaction_that_goes_hands_the_focus_on() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let tile = app.find(".rail-item.hue .tile").unwrap().swap_remove(0);
    app.click_on(&tile, Button::Left).unwrap();
    app.wait_until(".sd-conversation-row .title", |titles| {
        texts(titles).contains(&"Orchard · Engineering")
    });
    open(&mut app, "Orchard · Engineering");
    without_members(&mut app);
    // At first a bar is over the middle of it.
    let has = |node: &Node| {
        let text = node.text.as_deref();
        text.is_some_and(|text| text.contains("Quick summary"))
    };
    display.move_pointer(700, 300).unwrap();
    scroll_until(&mut app, -1, ".sd-message-body .words", |all| {
        all.iter().any(|node| has(node) && node.y > 140.0)
    });
    at_message(&mut app, "Orchard · Engineering", "Quick summary");
    are(&mut app, &["👍*", "💯"]);
    let row = app.wait_until(ROW, |rows| rows.len() == 1);
    app.hover_on(&row[0]).unwrap();
    react(&mut app, 1);
    are(&mut app, &["👍", "💯", "❤️*"]);
    picture(&mut app, "reactions.png");
    // Its own again, with the keyboard: into the message, and on past the bar and the text.
    press(&mut app, Key::ENTER);
    app.wait_until(".quick-reaction", |quick| {
        quick.first().is_some_and(|quick| quick.focused)
    });
    tab_to(&mut app, ".reaction.data-mine", |own| {
        own.iter().any(|pill| pill.focused)
    });
    picture(&mut app, "reaction-focus.png");
    press(&mut app, Key::ENTER);
    let pills = are(&mut app, &["👍", "💯"]);
    assert!(pills[1].focused, "{pills:?}");
    // It is still the message's: Escape goes back to it.
    press(&mut app, Key::ESCAPE);
    app.wait_until(ROW, |rows| rows.iter().any(|row| row.focused));
}
