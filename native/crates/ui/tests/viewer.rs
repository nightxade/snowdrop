//! The viewer over the window, in the demo, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo_with, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TILE: &str = ".media-tile.data-state-ready";
const VIEWER: &str = ".viewer";
const PICTURE: &str = ".viewer-picture";
const CAPTION: &str = ".viewer-caption";

/// Lucía's chat, with the pictures in it on screen.
fn pictures(display: &Display) -> App<'_> {
    let mut app = demo_with(display, &["files"]);
    open(&mut app, "Lucía Fenwick");
    app.wait_until(TILE, |tiles| !tiles.is_empty());
    display.move_pointer(700, 400).unwrap();
    display.scroll(-7).unwrap();
    // Those of the first message, and the wide one after it.
    app.wait_until(TILE, |tiles| tiles.len() >= 5 && tiles[0].y > 60.0);
    app
}

fn click_tile(app: &mut App<'_>, at: usize) {
    let tiles = app.find(TILE).unwrap();
    app.click_on(&tiles[at], Button::Left).unwrap();
    app.wait_for(PICTURE);
}

fn says(app: &mut App<'_>, caption: &str) {
    app.wait_until(CAPTION, |captions| texts(captions) == [caption]);
}

fn key(display: &Display, key: Key) {
    display.key(key, Modifiers::NONE).unwrap();
}

/// Width by height, in whole px.
#[allow(clippy::cast_possible_truncation, reason = "a size on a screen")]
fn size(node: &Node) -> (i32, i32) {
    (node.width.round() as i32, node.height.round() as i32)
}

#[test]
fn a_picture_opens_and_the_arrows_go_round() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = pictures(&display);
    click_tile(&mut app, 0);
    says(&mut app, "Lucía Fenwick · 1 of 5");
    // As large as it is, at nine tenths, which is what 100% is drawn at.
    let shown = app.wait_for(PICTURE);
    assert_eq!(size(&shown), (270, 360));
    std::thread::sleep(std::time::Duration::from_millis(400));
    picture(&mut app, "viewer.png");
    key(&display, Key::LEFT);
    says(&mut app, "Lucía Fenwick · 5 of 5");
    key(&display, Key::RIGHT);
    says(&mut app, "Lucía Fenwick · 1 of 5");
    let next = app.find(".viewer-nav").unwrap();
    app.click_on(&next[1], Button::Left).unwrap();
    says(&mut app, "Lucía Fenwick · 2 of 5");
    app.wait_for(PICTURE);
}

#[test]
fn escape_gives_the_focus_back_to_the_message() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = pictures(&display);
    click_tile(&mut app, 3);
    says(&mut app, "Lucía Fenwick · 4 of 5");
    // The keyboard does not get behind it.
    for _ in 0..6 {
        key(&display, Key::TAB);
    }
    // Nor do shortcuts.
    display.key(Key::DOWN, Modifiers::ALT).unwrap();
    says(&mut app, "Lucía Fenwick · 4 of 5");
    key(&display, Key::ESCAPE);
    app.wait_until(VIEWER, <[Node]>::is_empty);
    app.wait_until(".message-row.data-current", |rows| {
        rows.iter().any(|row| row.focused)
    });
}

#[test]
fn from_the_keyboard_it_opens_and_closes_onto_the_same_picture() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = pictures(&display);
    let tiles = app.find(TILE).unwrap();
    app.click_on(&tiles[4], Button::Left).unwrap();
    app.wait_for(PICTURE);
    key(&display, Key::ESCAPE);
    app.wait_until(VIEWER, <[Node]>::is_empty);
    display.move_pointer(5, 5).unwrap();
    key(&display, Key::ENTER);
    let on_it = |all: &[Node]| all.iter().any(|open| open.focused);
    for _ in 0..8 {
        if on_it(&app.find(".media-open").unwrap()) {
            break;
        }
        key(&display, Key::TAB);
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    key(&display, Key::ENTER);
    app.wait_for(PICTURE);
    key(&display, Key::ESCAPE);
    app.wait_until(VIEWER, <[Node]>::is_empty);
    app.wait_until(".media-open", on_it);
}

#[test]
fn a_click_beside_the_picture_closes_but_not_the_second_of_a_double_click() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = pictures(&display);
    let tiles = app.find(TILE).unwrap();
    app.click_on(&tiles[4], Button::Left).unwrap();
    app.click_on(&tiles[4], Button::Left).unwrap();
    // A wide one is made to fit.
    let shown = app.wait_for(PICTURE);
    says(&mut app, "Lucía Fenwick");
    assert!(app.find(".viewer-nav").unwrap().is_empty());
    let (wide, high) = size(&shown);
    assert!((2.99..3.01).contains(&(f64::from(wide) / f64::from(high))));
    std::thread::sleep(std::time::Duration::from_millis(450));
    picture(&mut app, "viewer-wide.png");
    app.click_on(&shown, Button::Left).unwrap();
    says(&mut app, "Lucía Fenwick");
    #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
    let below = (
        (shown.x + shown.width / 2.0) as i32,
        (shown.y + shown.height + 40.0) as i32,
    );
    display.move_pointer(below.0, below.1).unwrap();
    display.press(Button::Left).unwrap();
    display.release(Button::Left).unwrap();
    app.wait_until(VIEWER, <[Node]>::is_empty);
}

#[test]
fn it_is_saved_from_there() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = pictures(&display);
    click_tile(&mut app, 0);
    app.wait_until(".viewer-title", |title| texts(title) == ["p0.bmp"]);
    let buttons = app.find(".viewer-button").unwrap();
    app.click_on(&buttons[0], Button::Left).unwrap();
    let saved = display.folder().join("downloads/p0.bmp");
    app.wait_until(VIEWER, |_| saved.exists());
}

#[test]
fn a_strangers_other_pictures_still_wait() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = demo_with(&display, &["files"]);
    open(&mut app, "Marlowe Quist");
    display.move_pointer(700, 400).unwrap();
    display.scroll(-7).unwrap();
    // Above the message with several is one of the demo's, with one.
    let offers = app.wait_until(".media-tile .media-offer", |all| {
        all.len() >= 6 && all[1].y > 100.0
    });
    app.click_on(&offers[1], Button::Left).unwrap();
    app.wait_until(TILE, |tiles| tiles.len() == 1);
    click_tile(&mut app, 0);
    key(&display, Key::RIGHT);
    app.wait_until(".viewer-status", |all| !all.is_empty());
    std::thread::sleep(std::time::Duration::from_millis(400));
    picture(&mut app, "viewer-held.png");
    app.click(".viewer-status .button").unwrap();
    app.wait_for(PICTURE);
}
