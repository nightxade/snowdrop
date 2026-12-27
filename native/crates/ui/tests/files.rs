//! Pictures and files in messages, in the demo, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, demo_with, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TILE: &str = ".media-tile";
const CARD: &str = ".file-card";

fn opened<'a>(display: &'a Display, title: &str) -> App<'a> {
    let mut app = demo_with(display, &["files"]);
    open(&mut app, title);
    app
}

/// Its place and size in whole px.
#[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
fn at(node: &Node) -> [i32; 4] {
    [node.x, node.y, node.width, node.height].map(|side| side.round() as i32)
}

/// They are above what a request leaves in view.
fn up_to_the_cards(app: &mut App<'_>) {
    app.display.move_pointer(700, 400).unwrap();
    app.display.scroll(-3).unwrap();
    app.wait_until(CARD, |cards| cards.len() == 2 && cards[0].y > 100.0);
}

#[test]
fn pictures_and_files_are_in_their_places() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = opened(&display, "Lucía Fenwick");
    let cards = app.wait_until(CARD, |cards| cards.len() == 2);
    app.wait_until(TILE, |tiles| tiles.len() >= 2);
    picture(&mut app, "files.png");
    assert_eq!(at(&cards[0])[2], at(&cards[1])[2]);
    // A wide one alone in its message is no higher than its shape makes it.
    let tiles = app.find(TILE).unwrap();
    let wide = tiles.iter().map(at).find(|tile| tile[2] == 360);
    assert_eq!(wide.unwrap()[3], 120);
    let names = app.find(".file-name").unwrap();
    assert_eq!(texts(&names), ["plan.pdf", "Untitled file"]);
    let says = app.find(".file-meta").unwrap();
    assert_eq!(texts(&says), ["117 KB", "Couldn't download"]);
    let offers = app
        .find(".media-tile.data-state-error .media-offer")
        .unwrap();
    assert_eq!(offers.len(), 2);

    display.move_pointer(700, 400).unwrap();
    display.scroll(-6).unwrap();
    let tiles = app.wait_until(TILE, |tiles| tiles.len() >= 5);
    picture(&mut app, "pictures.png");
    let grid: Vec<_> = tiles.iter().take(4).map(at).collect();
    // Two by two, the last one with how many there are besides.
    assert!(grid[0][0] < grid[1][0] && grid[0][1] == grid[1][1]);
    assert!(grid[2][1] > grid[0][1] && grid[2][0] == grid[0][0]);
    let more = app.find(".media-more").unwrap();
    assert!(texts(&more).contains(&"+1"));
}

#[test]
fn a_strangers_files_wait_for_the_user() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = opened(&display, "Marlowe Quist");
    up_to_the_cards(&mut app);
    let held = ".media-tile.data-state-held";
    let before = app.wait_until(held, |tiles| tiles.len() >= 2).len();
    picture(&mut app, "files-held.png");
    assert!(app.find(".media-tile.data-state-ready").unwrap().is_empty());
    let says = app.find(".file-meta").unwrap();
    assert_eq!(texts(&says)[0], "117 KB · not downloaded");
    // The document lets itself be had alone.
    let buttons = app.find(".file-button").unwrap();
    app.click_on(&buttons[0], Button::Left).unwrap();
    app.wait_until(".file-meta", |says| texts(says)[0] == "117 KB");
    assert_eq!(app.find(held).unwrap().len(), before);
}

#[test]
fn a_file_is_saved_where_downloads_go() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = opened(&display, "Lucía Fenwick");
    app.wait_until(CARD, |cards| cards.len() == 2);
    let buttons = app.find(".file-button").unwrap();
    let folder = display.folder().join("downloads");
    for (click, name) in ["plan.pdf", "plan (1).pdf"].into_iter().enumerate() {
        app.click_on(&buttons[0], Button::Left).unwrap();
        app.wait_until(CARD, |_| folder.join(name).exists());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), click + 1);
    }
    assert_eq!(std::fs::read(folder.join("plan (1).pdf")).unwrap(), b"plan");
}

#[test]
fn the_keyboard_reaches_a_file_and_is_not_lost_with_its_button() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = opened(&display, "Marlowe Quist");
    up_to_the_cards(&mut app);
    let cards = app.wait_until(CARD, |cards| cards.len() == 2);
    app.click_on(&cards[0], Button::Left).unwrap();
    let row = ".message-row.data-current";
    app.wait_until(row, |rows| rows.iter().any(|row| row.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    let is_there = |all: &[Node]| all.iter().any(|button| button.focused);
    for _ in 0..12 {
        if is_there(&app.find(".file-button").unwrap()) {
            break;
        }
        display.key(Key::TAB, Modifiers::NONE).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    picture(&mut app, "file-focus.png");
    // A file that is here now has a button in the same place: the focus stays.
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".file-meta", |says| texts(says)[0] == "117 KB");
    assert!(app.find(".file-button").unwrap()[0].focused);
    // One that is on its way has none.
    display.key(Key::TAB, Modifiers::NONE).unwrap();
    app.wait_until(".file-button", |buttons| buttons[1].focused);
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(row, |rows| rows.iter().any(|row| row.focused));
    app.wait_until(".file-meta", |says| texts(says)[1] == "Couldn't download");
}

#[test]
fn the_demos_drawings_are_shown() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = demo(&display);
    let tile = app.find(".rail-item.hue .tile").unwrap().swap_remove(0);
    app.click_on(&tile, Button::Left).unwrap();
    let chat = "Orchard · Design Crit";
    app.wait_until(".sd-conversation-row .title", |titles| {
        texts(titles).contains(&chat)
    });
    open(&mut app, chat);
    app.wait_until(".media-tile.data-state-ready", |tiles| !tiles.is_empty());
    std::thread::sleep(std::time::Duration::from_millis(300));
    picture(&mut app, "drawings.png");
    assert!(app.find(".media-tile.data-state-error").unwrap().is_empty());
}
