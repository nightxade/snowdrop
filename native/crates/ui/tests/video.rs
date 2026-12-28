//! Videos in the chat and in the viewer, in the demo. Nothing is heard.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::thread::sleep;
use std::time::Duration;

use common::{demo_with, nth, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const PLAYER: &str = ".theatre";
const TIME: &str = ".play-time";

/// Lucía's chat, that ends with a video.
fn received(display: &Display) -> App<'_> {
    let mut app = demo_with(display, &["files"]);
    open(&mut app, "Lucía Fenwick");
    app.wait_until(".media-play", |all| !all.is_empty());
    app
}

/// Clicks the video at the end of the chat.
fn watch(app: &mut App<'_>) -> Node {
    let tiles = app.wait_until(".media-tile.data-state-ready", |all| !all.is_empty());
    app.click_on(tiles.last().unwrap(), Button::Left).unwrap();
    app.wait_for(PLAYER)
}

fn key(display: &Display, key: Key) {
    display.key(key, Modifiers::NONE).unwrap();
}

#[allow(clippy::cast_possible_truncation, reason = "a size on a screen")]
fn size(node: &Node) -> (i32, i32) {
    (node.width.round() as i32, node.height.round() as i32)
}

fn time_is(app: &mut App<'_>, what: impl Fn(&str) -> bool) {
    app.wait_until(TIME, nth(0, |one| one.text.as_deref().is_some_and(&what)));
}

/// The time does not stay at `start`. A certain second may pass while the computer is busy.
fn it_moves_on_from(app: &mut App<'_>, start: &str) {
    time_is(app, |time| time != start);
}

#[test]
fn a_video_plays_each_time_it_is_opened() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = received(&display);
    // The chat shows a picture of it.
    app.wait_until(".media-tile.data-blank", <[Node]>::is_empty);
    sleep(Duration::from_millis(300));
    picture(&mut app, "video-tile.png");
    for _ in 0..2 {
        let shown = watch(&mut app);
        assert_eq!(size(&shown), (324, 576));
        it_moves_on_from(&mut app, "0:00");
        let times = app.find(TIME).unwrap();
        assert_eq!(texts(&times)[1], "0:04");
        picture(&mut app, "video.png");
        key(&display, Key::ESCAPE);
        app.wait_until(".viewer", <[Node]>::is_empty);
    }
}

#[test]
fn it_is_paused_sought_and_played_again() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = received(&display);
    let shown = watch(&mut app);
    // The arrows are the viewer's until the video has the focus.
    app.click_on(&shown, Button::Left).unwrap();
    app.wait_for(".theatre.data-paused");
    key(&display, Key::RIGHT);
    time_is(&mut app, |time| time == "0:04");
    key(&display, Key::LEFT);
    time_is(&mut app, |time| time == "0:00");
    // By the slider, to about the middle.
    let place = app.wait_for(".play-place");
    app.click_on(&place, Button::Left).unwrap();
    time_is(&mut app, |time| time == "0:02" || time == "0:01");
    sleep(Duration::from_millis(200));
    picture(&mut app, "video-paused.png");
    app.wait_for(".theatre.data-paused");
    let buttons = app.find(".play-button").unwrap();
    app.click_on(&buttons[0], Button::Left).unwrap();
    app.wait_until(".theatre.data-paused", <[Node]>::is_empty);
    // At its end it stops, and starts over.
    app.wait_for(".theatre.data-paused");
    time_is(&mut app, |time| time == "0:04");
    app.click_on(&buttons[0], Button::Left).unwrap();
    it_moves_on_from(&mut app, "0:04");
}

#[test]
fn a_video_of_unknown_size_is_shown_once_its_size_is_known() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = demo_with(&display, &["files", "unsized"]);
    open(&mut app, "Lucía Fenwick");
    // It is only on screen once it has a size, and that is its own.
    let shown = watch(&mut app);
    assert_eq!(size(&shown), (324, 576));
    it_moves_on_from(&mut app, "0:00");
    assert_eq!(size(&app.wait_for(PLAYER)), (324, 576));
}

#[test]
fn a_video_follows_the_window() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = received(&display);
    watch(&mut app);
    display.resize(700, 560).unwrap();
    app.wait_until(PLAYER, |all| all[0].height < 500.0);
    let shown = app.wait_for(PLAYER);
    let window = app.wait_for(".sd-app");
    assert!(shown.y >= window.y && shown.y + shown.height <= window.y + window.height);
    assert!(shown.height > window.height / 2.0);
    let shape = shown.width / shown.height;
    assert!((shape - 360.0 / 640.0).abs() < 0.01, "{shape}");
    picture(&mut app, "video-small-window.png");
}
