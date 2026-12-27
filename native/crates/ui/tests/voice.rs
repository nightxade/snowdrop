//! Voice notes and songs in a chat, and what plays over it, in the demo. Nothing is heard.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo_with, nth, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TOGGLE: &str = ".voice-toggle";
const TIME: &str = ".voice-time";
const DOT: &str = ".voice-dot";
const RATE: &str = ".now-playing .voice-rate .text";
const PLAYING: &str = ".now-playing";
const BROKEN: usize = 0;
const FIRST: usize = 1;
const SECOND: usize = 2;

/// Rafferty's chat: a broken note, one of three seconds, a song, and a note of two seconds.
fn received(display: &Display) -> App<'_> {
    let mut app = demo_with(display, &["voice"]);
    open(&mut app, "Rafferty Obi");
    app.wait_until(TOGGLE, |all| all.len() == 3);
    // Both that can be heard were listened to.
    app.wait_until(TIME, |times| texts(times)[1..] == ["0:03", "0:02"]);
    app
}

fn press(app: &mut App<'_>, selector: &str, which: usize) {
    let all = app.find(selector).unwrap();
    app.click_on(&all[which], Button::Left).unwrap();
}

fn key(display: &Display, key: Key) {
    display.key(key, Modifiers::NONE).unwrap();
}

#[test]
fn notes_follow_each_other_and_are_played_then() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = received(&display);
    assert_eq!(app.find(DOT).unwrap().len(), 3);
    assert!(app.find(PLAYING).unwrap().is_empty());
    picture(&mut app, "voice.png");

    press(&mut app, TOGGLE, FIRST);
    app.wait_for(PLAYING);
    let title = app.find(".playing-title").unwrap();
    assert_eq!(texts(&title), ["Rafferty Obi"]);
    app.wait_until(DOT, |dots| dots.len() == 2);
    app.wait_until(TIME, nth(FIRST, |one| one.text.as_deref() == Some("0:01")));
    picture(&mut app, "voice-playing.png");
    // The other one begins by itself, past the song.
    app.wait_until(DOT, |dots| dots.len() == 1);
    app.wait_until(TIME, |times| {
        times.len() > SECOND && texts(times)[FIRST] == "0:03" && texts(times)[SECOND] != "0:02"
    });
    app.wait_until(PLAYING, <[Node]>::is_empty);
}

#[test]
fn a_place_is_gone_to_by_pointer_and_by_key() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = received(&display);
    // The middle of the first one: it plays from there.
    press(&mut app, ".voice-scrubber", FIRST);
    app.wait_for(PLAYING);
    app.wait_until(
        TIME,
        nth(FIRST, |one| {
            one.text
                .as_deref()
                .is_some_and(|text| text.starts_with("0:01"))
        }),
    );
    press(&mut app, TOGGLE, FIRST);
    app.wait_until(".voice-rate", |rates| rates.len() == 1);
    // The bars have the focus still.
    key(&display, Key::HOME);
    app.wait_until(TIME, nth(FIRST, |one| one.text.as_deref() == Some("0:03")));
    key(&display, Key::RIGHT);
    app.wait_until(TIME, nth(FIRST, |one| one.text.as_deref() == Some("0:02")));
    key(&display, Key::UP);
    app.wait_until(TIME, nth(FIRST, |one| one.text.as_deref() == Some("0:01")));
    key(&display, Key::LEFT);
    app.wait_until(TIME, nth(FIRST, |one| one.text.as_deref() == Some("0:02")));
    picture(&mut app, "voice-paused.png");
}

#[test]
fn it_plays_on_in_another_chat_and_is_stopped_there() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = received(&display);
    press(&mut app, TOGGLE, FIRST);
    app.wait_until(RATE, |rates| texts(rates) == ["1×"]);
    press(&mut app, ".now-playing .playing-toggle", 0);
    app.wait_until(".now-playing .voice-rate", <[Node]>::is_empty);
    open(&mut app, "Annika Moreau");
    app.wait_for(PLAYING);
    press(&mut app, ".now-playing .playing-toggle", 0);
    app.wait_for(".now-playing .voice-rate");
    press(&mut app, ".now-playing .voice-rate", 0);
    app.wait_until(RATE, |rates| texts(rates) == ["1.5×"]);
    press(&mut app, ".playing-close", 0);
    app.wait_until(PLAYING, <[Node]>::is_empty);
}

#[test]
fn a_broken_note_says_so() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = received(&display);
    let sizes = app.find(TIME).unwrap();
    assert_eq!(texts(&sizes)[BROKEN], "4 B");
    press(&mut app, TOGGLE, BROKEN);
    let problem = app.wait_for(".voice-problem");
    assert_eq!(problem.text.as_deref(), Some("Can't play this"));
    app.wait_until(PLAYING, <[Node]>::is_empty);
    assert_eq!(app.find(DOT).unwrap().len(), 3);
}

#[test]
fn a_song_plays_in_its_card() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = received(&display);
    app.wait_until(".file-card .play-time", |times| {
        texts(times) == ["0:00", "0:30"]
    });
    press(&mut app, ".file-card .play-button", 0);
    app.wait_until(
        ".file-card .play-time",
        nth(0, |one| one.text.as_deref() == Some("0:01")),
    );
    // To its middle.
    press(&mut app, ".file-card .play-place", 0);
    app.wait_until(
        ".file-card .play-time",
        nth(0, |one| {
            matches!(one.text.as_deref(), Some("0:15" | "0:16"))
        }),
    );
    picture(&mut app, "song.png");
    // It is no voice note: nothing shows it elsewhere.
    assert!(app.find(PLAYING).unwrap().is_empty());
}
