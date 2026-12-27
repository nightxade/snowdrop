//! Custom emoji: their pictures in messages, and the user's own.
#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo_with, open, picture};
use snowdrop_journey::{Button, Display};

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
