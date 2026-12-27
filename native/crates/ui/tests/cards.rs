//! Stickers and the cards of links, in the demo, with real clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo_with, open, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TOAST: &str = ".toast .title";
const TITLE: &str = ".modal-header .title";

fn started<'a>(display: &'a Display, chat: &str) -> App<'a> {
    let mut app = demo_with(display, &["cards"]);
    open(&mut app, chat);
    app.wait_until(".link-title", |titles| titles.len() == 2);
    app
}

#[test]
fn a_link_has_a_card_that_opens_it() {
    let display = Display::start(1200, 1000).unwrap();
    let mut app = started(&display, "Lucía Fenwick");
    let hosts = app.find(".link-host").unwrap();
    assert_eq!(texts(&hosts), ["example.com", "example.com"]);
    let cards = app.find(".link-card").unwrap();
    // The small picture is beside the words, the wide one below them and across the card.
    let pictures = app.find(".link-picture").unwrap();
    assert_eq!((pictures[0].width, pictures[0].height), (72.0, 72.0));
    assert!((pictures[1].width - cards[1].width).abs() <= 2.0);
    let edge = |node: &Node| node.x + node.width;
    let left = edge(&cards[0]) - edge(&pictures[0]);
    assert!((0.0..=16.0).contains(&left), "{left} px beside the picture");
    picture(&mut app, "cards.png");
    app.click_on(&cards[1], Button::Left).unwrap();
    app.wait_until(TOAST, |said| {
        texts(said) == ["Opened https://www.example.com/sea"]
    });
}

#[test]
fn a_sticker_opens_its_pack_which_is_installed() {
    let display = Display::start(1200, 1000).unwrap();
    let mut app = started(&display, "Lucía Fenwick");
    // One that can't be had says so.
    let chips = app.wait_until(".sticker-chip", |chips| chips.len() == 1);
    assert!(chips[0].width < 120.0, "it is as wide as what it says");
    app.click(".sticker-open").unwrap();
    app.wait_until(TITLE, |title| texts(title) == ["Winter Folk"]);
    app.wait_until(".pack-cell", |cells| cells.len() == 10);
    let count = app.wait_until(".pack-count", |count| count.len() == 1);
    assert_eq!(texts(&count), ["10 stickers"]);
    let cells = app.find(".pack-cell").unwrap();
    assert!(
        count[0].x < cells[1].x + cells[1].width,
        "it is beside the cover"
    );
    assert!(count[0].height < 24.0, "it is on one line");
    let install = ".modal-footer .button";
    let focused = |nodes: &[Node]| nodes.iter().any(|node| node.focused);
    app.wait_until(install, focused);
    picture(&mut app, "pack.png");
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".pack-status", |status| {
        texts(status) == ["Installed. It’s in your sticker picker."]
    });
    // It is still there to stand on.
    app.wait_until(install, focused);
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
}

#[test]
fn nothing_of_a_strangers_is_fetched_or_followed() {
    let display = Display::start(1200, 1000).unwrap();
    let mut app = started(&display, "Marlowe Quist");
    let chips = app.wait_until(".sticker-chip", |chips| chips.len() == 2);
    assert!(app.find(".sticker-open").unwrap().is_empty());
    picture(&mut app, "cards-held.png");
    let cards = app.find(".link-card").unwrap();
    app.click_on(&cards[1], Button::Left).unwrap();
    let downloads = app.find(".sticker-download").unwrap();
    app.click_on(&downloads[1], Button::Left).unwrap();
    app.wait_until(".sticker-chip", |left| left.len() == chips.len() - 1);
    app.wait_for(".sticker-open");
    assert!(app.find(TOAST).unwrap().is_empty());
}
