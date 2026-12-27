//! What was shared in a chat, in the demo, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, demo_with, item, nth, open, picture, scroll_until, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const PANEL: &str = ".gallery";
const TOGGLE: &str = ".sd-gallery-toggle";
const TAB: &str = ".gallery-tab";
const SQUARE: &str = ".gallery-open";
const READY: &str = ".gallery-square.data-state-ready";
const NAME: &str = ".gallery-name";
const CAPTION: &str = ".viewer-caption";

fn press(app: &App<'_>, key: Key) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

fn has_focus(app: &mut App<'_>, selector: &str) {
    app.wait_until(selector, |all| all.iter().any(|node| node.focused));
}

fn focus_on(app: &mut App<'_>, selector: &str, at: usize) {
    app.wait_until(selector, |all| all.get(at).is_some_and(|node| node.focused));
}

/// The gallery of a chat, opened with its button.
fn gallery<'a>(display: &'a Display, arguments: &[&str], title: &str) -> App<'a> {
    let mut app = demo_with(display, arguments);
    open(&mut app, title);
    app.click(TOGGLE).unwrap();
    app.wait_for(PANEL);
    app
}

/// Goes to another tab, by its place.
fn tab(app: &mut App<'_>, at: usize) {
    let tabs = app.find(TAB).unwrap();
    app.click_on(&tabs[at], Button::Left).unwrap();
    app.wait_until(&format!("{TAB}.data-active"), |now| {
        now.len() == 1 && now[0].x.to_bits() == tabs[at].x.to_bits()
    });
}

#[test]
fn pictures_are_gone_through_with_the_keys() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = gallery(&display, &["files"], "Lucía Fenwick");
    // The demo has some of its own below these.
    let ready = |all: &[Node]| all.len() >= 7;
    app.wait_until(READY, ready);
    picture(&mut app, "gallery-media.png");
    has_focus(&mut app, TOGGLE);

    let tabs = app.find(TAB).unwrap();
    app.click_on(&tabs[0], Button::Left).unwrap();
    focus_on(&mut app, TAB, 0);
    press(&app, Key::TAB);
    focus_on(&mut app, SQUARE, 0);
    press(&app, Key::RIGHT);
    focus_on(&mut app, SQUARE, 1);
    press(&app, Key::DOWN);
    focus_on(&mut app, SQUARE, 4);
    press(&app, Key::UP);
    focus_on(&mut app, SQUARE, 1);
    press(&app, Key::HOME);
    focus_on(&mut app, SQUARE, 0);

    // The newest is the video, then what is nowhere to be had, then the wide one.
    press(&app, Key::ENTER);
    let first = app.wait_until(".viewer-title", |all| texts(all) == ["portrait.mp4"]);
    assert_eq!(first.len(), 1);
    let caption = app.wait_until(CAPTION, |all| !texts(all).is_empty());
    let caption = texts(&caption)[0].to_owned();
    assert!(caption.starts_with("Lucía Fenwick · "), "{caption}");
    for _ in 0..3 {
        press(&app, Key::RIGHT);
    }
    app.wait_until(".viewer-title", |all| texts(all) == ["wide.bmp"]);
    // Past the last of its message to the one before.
    press(&app, Key::RIGHT);
    app.wait_until(".viewer-title", |all| texts(all) == ["p0.bmp"]);
    press(&app, Key::ESCAPE);
    focus_on(&mut app, SQUARE, 0);
    press(&app, Key::ESCAPE);
    app.wait_until(PANEL, <[Node]>::is_empty);
    has_focus(&mut app, TOGGLE);
}

#[test]
fn only_what_is_near_is_fetched_and_the_end_brings_more() {
    let display = Display::start(1200, 700).unwrap();
    let mut app = gallery(&display, &["album"], "Lucía Fenwick");
    app.wait_until(READY, |all| !all.is_empty());
    app.wait_until(SQUARE, |all| all.len() == 40);
    app.wait_until(".gallery-square.data-state-far", |all| !all.is_empty());
    app.display.move_pointer(1000, 400).unwrap();
    scroll_until(&mut app, 5, SQUARE, |all| all.len() >= 90);
    scroll_until(&mut app, 5, ".gallery-more", <[Node]>::is_empty);
    // The first ones are let go of.
    app.wait_until(
        ".gallery-square",
        nth(0, |one| {
            one.classes.iter().any(|class| class == "data-state-far")
        }),
    );
}

#[test]
fn a_file_is_kept_and_its_message_gone_to() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = gallery(&display, &["files"], "Lucía Fenwick");
    let tabs = app.find(TAB).unwrap();
    app.click_on(&tabs[0], Button::Left).unwrap();
    focus_on(&mut app, TAB, 0);
    // Round to the last tab.
    press(&app, Key::LEFT);
    focus_on(&mut app, TAB, 3);
    // Tab goes by where things are, which is known once they were laid out.
    app.wait_until(NAME, |all| {
        texts(all)[..] == ["plan.pdf", "Untitled file"] && all[0].y < all[1].y
    });
    press(&app, Key::TAB);
    focus_on(&mut app, ".gallery-row .icon-button", 0);
    press(&app, Key::ENTER);
    let file = display.folder().join("downloads/plan.pdf");
    app.wait_until(PANEL, |_| file.exists());
    picture(&mut app, "gallery-files.png");
    // Once: the button is there for another.
    assert_eq!(
        std::fs::read_dir(file.parent().unwrap()).unwrap().count(),
        1
    );

    let jumps = app.find(".sd-gallery-jump").unwrap();
    app.click_on(&jumps[0], Button::Left).unwrap();
    has_focus(&mut app, ".message-row.data-current");
    app.wait_for(PANEL);
}

#[test]
fn a_sound_begins_when_it_is_asked_for() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = gallery(&display, &["voice"], "Rafferty Obi");
    tab(&mut app, 1);
    let shown = app.wait_until(NAME, |all| all.len() >= 4);
    assert_eq!(texts(&shown)[1], "song.wav");
    let plays = app.find(".gallery-row .icon-button").unwrap();
    // Each has two buttons.
    app.click_on(&plays[2], Button::Left).unwrap();
    app.wait_for(".gallery .steering");
    has_focus(&mut app, ".gallery .play-button");
    app.wait_until(".gallery .play-time", |all| {
        all.first()
            .is_some_and(|time| time.text.as_deref() != Some("0:00"))
    });
    picture(&mut app, "gallery-audio.png");
}

#[test]
fn links_open_but_not_a_strangers() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = gallery(&display, &["cards"], "Lucía Fenwick");
    tab(&mut app, 2);
    app.wait_until(NAME, |all| {
        all.len() >= 2 && texts(all)[0] == "All about sea"
    });
    app.wait_until(".gallery-thumb", |all| all.len() == 2);
    // Beside the words, not in their place.
    let leading = app.find(".gallery-leading").unwrap();
    assert!((leading[0].width - 36.0).abs() < 1.0, "{leading:?}");
    picture(&mut app, "gallery-links.png");
    let links = app.find(".gallery-url").unwrap();
    app.click_on(&links[0], Button::Left).unwrap();
    app.wait_until(".toast .title", |all| {
        texts(all) == ["Opened https://www.example.com/sea"]
    });

    // Another chat has another gallery, and that stays open.
    open(&mut app, "Marlowe Quist");
    app.wait_until(&format!("{TAB}.data-active"), |now| texts(now) == ["Media"]);
    tab(&mut app, 2);
    let links = app.wait_until(".gallery-url", |all| all.len() == 2);
    assert!(app.find(".gallery-thumb").unwrap().is_empty());
    app.click_on(&links[1], Button::Left).unwrap();
    app.display.move_pointer(5, 5).unwrap();
    assert_eq!(app.find(".toast").unwrap().len(), 1);
}

#[test]
fn a_strangers_pictures_wait_to_be_asked_for() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = gallery(&display, &["files"], "Marlowe Quist");
    let held = ".gallery-square.data-state-held";
    app.wait_until(held, |all| all.len() >= 9);
    assert!(app.find(READY).unwrap().is_empty());
    picture(&mut app, "gallery-held.png");
    let squares = app.find(".gallery-square").unwrap();
    app.click_on(&squares[3], Button::Left).unwrap();
    app.wait_until(READY, |all| all.len() == 1);
}

#[test]
fn the_menu_and_the_details_know_the_way() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Allotment Plot 14");
    app.wait_for(".members");
    app.click(".chat-title").unwrap();
    let entries = app.wait_until(".about-list .button", |all| !all.is_empty());
    app.click_on(&entries[0], Button::Left).unwrap();
    app.wait_for(PANEL);
    // It has the place of the members.
    app.wait_until(".members", <[Node]>::is_empty);
    let squares = app.wait_until(SQUARE, |all| !all.is_empty());
    app.click_on(&squares[0], Button::Right).unwrap();
    let there = item(&mut app, "Go to message");
    app.click_on(&there, Button::Left).unwrap();
    has_focus(&mut app, ".message-row.data-current");

    // The search takes the same place.
    app.display.key('f', Modifiers::CTRL).unwrap();
    app.wait_for(".chat-search");
    app.wait_until(PANEL, <[Node]>::is_empty);
    app.click(TOGGLE).unwrap();
    app.wait_for(PANEL);
    app.wait_until(".chat-search", <[Node]>::is_empty);
    // A kind nobody shared here.
    tab(&mut app, 1);
    app.wait_until(".gallery-nothing .title", |all| texts(all) == ["No audio"]);
    picture(&mut app, "gallery-empty.png");
}
