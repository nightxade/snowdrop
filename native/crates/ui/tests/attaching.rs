//! Files that go with a message, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, demo_with, item, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const COMPOSER: &str = ".sd-composer .composer-text";
const NAMES: &str = ".tray-name";
const BUTTONS: &str = ".composer-button";

/// What the demo finds when the user chooses or pastes files.
fn make_files(display: &Display) {
    let folder = display.folder();
    std::fs::write(folder.join("notes.txt"), "Bring boots.").unwrap();
    // Two by two pixels, as plain as a picture can be.
    let mut drawing = b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x02\0\0\0\x02\0\0\0".to_vec();
    drawing.extend([1, 0, 24, 0]);
    drawing.extend([0; 24]);
    drawing.extend([
        90, 60, 200, 60, 200, 90, 0, 0, 200, 60, 90, 90, 200, 60, 0, 0,
    ]);
    std::fs::write(folder.join("drawing.bmp"), drawing).unwrap();
}

fn is_ready(app: &mut App<'_>, names: &[&str]) {
    app.wait_until(NAMES, |shown| texts(shown) == names);
    app.wait_until(COMPOSER, |field| field[0].focused);
}

fn paste(display: &Display) {
    display.hold(Modifiers::CTRL).unwrap();
    display.type_text("v").unwrap();
    display.hold(Modifiers::NONE).unwrap();
}

#[test]
fn files_are_chosen_taken_out_and_sent() {
    let display = Display::start(1200, 800).unwrap();
    make_files(&display);
    let mut app = demo(&display);
    open(&mut app, "Rafferty Obi");
    let more = app.wait_until(BUTTONS, |all| all.len() >= 2).pop().unwrap();
    app.click_on(&more, Button::Left).unwrap();
    let upload = item(&mut app, "Upload a file");
    app.click_on(&upload, Button::Left).unwrap();
    is_ready(&mut app, &["notes.txt", "drawing.bmp"]);
    // Both have the same place, whatever is in it.
    let places = app.wait_until(".tray-place", |places| places[1].height > 0.0);
    assert!((places[0].height - places[1].height).abs() < 0.5);
    assert!(places[0].height > 80.0, "{places:?}");
    let below = app.find(".tray-size").unwrap().remove(0);
    assert!(below.y + below.height < app.wait_for(COMPOSER).y);
    assert!((places[0].width - places[1].width).abs() < 0.5);
    assert_eq!(texts(&app.find(".tray-size").unwrap()), ["12 B", "70 B"]);
    picture(&mut app, "tray.png");
    // They wait in their chat.
    open(&mut app, "Book Nook");
    app.wait_until(NAMES, <[Node]>::is_empty);
    open(&mut app, "Rafferty Obi");
    app.wait_until(NAMES, |names| names.len() == 2);
    let remove = app.find(".tray-remove").unwrap();
    app.click_on(&remove[0], Button::Left).unwrap();
    is_ready(&mut app, &["drawing.bmp"]);
    // It goes without a word.
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(NAMES, <[Node]>::is_empty);
    picture(&mut app, "tray-sent.png");
    let composer = app.wait_for(COMPOSER);
    let is_last = |tile: &Node| tile.y < composer.y && tile.y > composer.y - 200.0;
    app.wait_until(".media-tile", |tiles| tiles.iter().any(is_last));
}

#[test]
fn copied_files_are_attached_and_copied_text_is_written() {
    let display = Display::start(1200, 800).unwrap();
    make_files(&display);
    let mut app = demo_with(&display, &["copied-files"]);
    open(&mut app, "Rafferty Obi");
    app.click(COMPOSER).unwrap();
    app.wait_until(COMPOSER, |field| field[0].focused);
    paste(&display);
    is_ready(&mut app, &["notes.txt", "drawing.bmp"]);
    assert_eq!(app.wait_for(COMPOSER).text.as_deref(), Some(""));
    // Text of the field's own, copied and pasted twice over what was selected.
    display.type_text("ha").unwrap();
    display.hold(Modifiers::CTRL).unwrap();
    display.type_text("ac").unwrap();
    display.hold(Modifiers::NONE).unwrap();
    paste(&display);
    paste(&display);
    app.wait_until(COMPOSER, |field| field[0].text.as_deref() == Some("haha"));
    is_ready(&mut app, &["notes.txt", "drawing.bmp"]);
}

#[test]
fn a_copied_picture_is_attached() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["copied-picture"]);
    open(&mut app, "Rafferty Obi");
    app.click(COMPOSER).unwrap();
    app.wait_until(COMPOSER, |field| field[0].focused);
    paste(&display);
    is_ready(&mut app, &["pasted-image.png"]);
    picture(&mut app, "tray-pasted.png");
}

/// Only what the chat does with a drag: the display knows none, see the demo.
#[test]
fn files_are_dropped_on_an_open_chat() {
    let display = Display::start(1200, 800).unwrap();
    make_files(&display);
    let mut app = demo_with(&display, &["dragged-files"]);
    open(&mut app, "Rafferty Obi");
    let press = |key| display.key(key, Modifiers::NONE).unwrap();
    press(Key::F7);
    app.wait_for(".sd-drop-overlay");
    picture(&mut app, "drop.png");
    press(Key::F8);
    app.wait_until(".sd-drop-overlay", <[Node]>::is_empty);
    press(Key::F7);
    app.wait_for(".sd-drop-overlay");
    press(Key::F9);
    is_ready(&mut app, &["notes.txt", "drawing.bmp"]);
    app.wait_until(".sd-drop-overlay", <[Node]>::is_empty);
}
