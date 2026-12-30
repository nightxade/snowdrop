//! Voice notes that are recorded with real keys and clicks. What is recorded is a tone the app
//! makes itself: no test listens to a microphone, or is heard.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::time::Duration;

use common::{COMPOSER, CURRENT, demo, demo_with, item, nth, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const RECORDER: &str = ".recorder";
const TIMER: &str = ".recorder-timer";
const SEND: &str = ".recorder .primary";
const TROUBLE: &str = ".composer-error";
const NOTES: &str = ".message-row .voice-player";

fn begins(app: &mut App<'_>) {
    app.click(".composer-more").unwrap();
    let entry = item(app, "Voice message");
    app.click_on(&entry, Button::Left).unwrap();
    app.wait_until(RECORDER, |bar| bar.len() == 1 && bar[0].focused);
}

/// Shorter ones are thrown away.
fn has_a_second(app: &mut App<'_>) {
    app.pass(Duration::from_millis(1_500));
    app.wait_until(TIMER, |timer| texts(timer) == ["0:01"]);
}

#[test]
fn a_voice_note_is_recorded_and_sent() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Rafferty Obi");
    app.click(".composer-more").unwrap();
    app.wait_until(".menu-item .hint", |hints| texts(hints) == ["Ctrl+Shift+Y"]);
    picture(&mut app, "voice-menu.png");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    begins(&mut app);
    has_a_second(&mut app);
    picture(&mut app, "recording.png");
    assert!(app.find(COMPOSER).unwrap().is_empty());
    app.click(SEND).unwrap();
    app.wait_until(RECORDER, <[Node]>::is_empty);
    app.wait_until(COMPOSER, |field| field.len() == 1 && field[0].focused);
    let note = app.wait_until(NOTES, |notes| notes.len() == 1);
    assert!(note[0].width > 100.0);
    app.wait_until(".message-row .voice-time", |time| texts(time) == ["0:01"]);
    picture(&mut app, "recorded.png");
}

#[test]
fn escape_stops_it_and_keeps_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Rafferty Obi");
    let shortcut = || display.key(Key::from('Y'), Modifiers::CTRL | Modifiers::SHIFT);
    let press = |key| display.key(key, Modifiers::NONE).unwrap();
    shortcut().unwrap();
    app.wait_until(RECORDER, |bar| bar.len() == 1 && bar[0].focused);
    has_a_second(&mut app);
    // From a button of it too.
    press(Key::TAB);
    app.wait_until(".recorder .ghost", nth(0, |one| one.focused));
    press(Key::ESCAPE);
    app.wait_until(".sd-voice-draft .voice-player", |player| player.len() == 1);
    app.wait_until(".voice-toggle", nth(0, |one| one.focused));
    assert!(app.find(TIMER).unwrap().is_empty());
    // It waits there while the user is with the messages.
    press(Key::ESCAPE);
    app.wait_until(CURRENT, |rows| rows.iter().any(|row| row.focused));
    let cancel = app.wait_for(".sd-voice-draft .ghost");
    app.click_on(&cancel, Button::Left).unwrap();
    app.wait_until(RECORDER, <[Node]>::is_empty);
    app.wait_until(COMPOSER, |field| field.len() == 1);
    app.click(COMPOSER).unwrap();
    app.wait_until(COMPOSER, |field| field[0].focused);
    // There is something else to send.
    display.type_text("hello").unwrap();
    shortcut().unwrap();
    app.click(".composer-more").unwrap();
    app.wait_until(".menu-item", |items| items.len() == 1);
    assert!(app.find(RECORDER).unwrap().is_empty());
    assert!(app.find(NOTES).unwrap().is_empty());
}

#[test]
fn whoever_goes_to_another_app_finds_the_recording_there() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["other-window"]);
    open(&mut app, "Rafferty Obi");
    let press = |key| display.key(key, Modifiers::NONE).unwrap();
    let is_draft = |app: &mut App<'_>| {
        app.wait_until(".recorder .voice-player", |player| player.len() == 1);
    };
    begins(&mut app);
    has_a_second(&mut app);
    press(Key::F7);
    is_draft(&mut app);
    assert!(app.find(TIMER).unwrap().is_empty());
    press(Key::F7);
    // The keys go where the keyboard is, and that comes back a moment later.
    app.wait_until(".demo-active", |window| window.len() == 1);
    // It can be listened to, and has no name to say whose it is.
    app.wait_until(".voice-toggle", nth(0, |one| one.focused));
    press(Key::ENTER);
    app.wait_until(".playing-title", |title| texts(title) == ["Voice message"]);
    picture(&mut app, "voice-draft.png");
    // It is still there after a look at another chat, and silent.
    open(&mut app, "Priya Castellan");
    app.wait_until(COMPOSER, |field| field.len() == 1);
    app.wait_until(".now-playing", <[Node]>::is_empty);
    open(&mut app, "Rafferty Obi");
    is_draft(&mut app);
    app.click(SEND).unwrap();
    app.wait_until(NOTES, |notes| notes.len() == 1);
    app.wait_until(COMPOSER, |field| field.len() == 1 && field[0].focused);
}

#[test]
fn an_unanswered_microphone_is_waited_for_and_given_up() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["silent-microphone"]);
    open(&mut app, "Rafferty Obi");
    begins(&mut app);
    common::a_while(&mut app);
    let send = app.wait_for(SEND);
    assert!(!send.enabled, "{send:?}");
    picture(&mut app, "microphone-asked.png");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(RECORDER, <[Node]>::is_empty);
    assert!(app.find(TROUBLE).unwrap().is_empty());
    // It can be tried again, and written instead.
    begins(&mut app);
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(COMPOSER, |field| field.len() == 1 && field[0].focused);
    display.type_text("hello").unwrap();
    app.wait_until(COMPOSER, |field| texts(field) == ["hello"]);
}

#[test]
fn a_refused_microphone_is_told_of() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["no-microphone"]);
    open(&mut app, "Rafferty Obi");
    let is_told = |app: &mut App<'_>| {
        app.wait_until(TROUBLE, |all| {
            texts(all)
                .iter()
                .any(|text| text.contains("use the microphone"))
        });
        app.wait_until(RECORDER, <[Node]>::is_empty);
    };
    display
        .key(Key::from('Y'), Modifiers::CTRL | Modifiers::SHIFT)
        .unwrap();
    is_told(&mut app);
    picture(&mut app, "microphone-refused.png");
    app.click(".composer-more").unwrap();
    let entry = item(&mut app, "Voice message");
    app.click_on(&entry, Button::Left).unwrap();
    is_told(&mut app);
    assert!(app.find(NOTES).unwrap().is_empty());
}
