//! Everything has its place at every zoom.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]
#![allow(clippy::float_cmp, reason = "a width that changed at all")]

mod common;

use common::{COMPOSER, demo_with, open, picture, texts};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const WINDOW: &str = ".sd-app";
const RAIL: &str = ".sd-rail";

fn zoom_to(app: &mut App<'_>, percent: u32) {
    let key = if percent > 100 { '+' } else { '-' };
    // What the window says about it goes away again. How wide this is stays.
    let usual = app.wait_for(RAIL).width;
    let wanted = usual * f64::from(percent) / 100.0;
    let mut before = usual;
    for _ in 0..8 {
        app.display.key(key, Modifiers::CTRL).unwrap();
        let rail = app.wait_until(RAIL, |all| all.len() == 1 && all[0].width != before);
        before = rail[0].width;
        if (before - wanted).abs() < 0.02 * usual {
            return;
        }
    }
    panic!("it never is at {percent}%: {before}, not {wanted}");
}

fn right(node: &Node) -> f64 {
    node.x + node.width
}

fn bottom(node: &Node) -> f64 {
    node.y + node.height
}

#[track_caller]
fn is_inside(inner: &Node, window: &Node) {
    assert!(
        inner.x >= window.x - 1.0
            && inner.y >= window.y - 1.0
            && right(inner) <= right(window) + 1.0
            && bottom(inner) <= bottom(window) + 1.0,
        "{inner:?} is not inside {window:?}"
    );
}

#[track_caller]
fn stands_still(app: &mut App<'_>, selector: &str) -> Node {
    let before = std::cell::Cell::new(None);
    let all = app.wait_until(selector, |all| {
        let now = all.first().map(|one| (one.x, one.y, one.width, one.height));
        now.is_some() && before.replace(now) == now
    });
    all.into_iter().next().unwrap()
}

/// Waits until it stands still, and is inside of the window.
#[track_caller]
fn fits(app: &mut App<'_>, selector: &str) -> Node {
    let node = stands_still(app, selector);
    is_inside(&node, &app.wait_for(WINDOW));
    node
}

#[test]
fn the_window_is_filled_at_every_zoom() {
    for arguments in [&[][..], &["tui"]] {
        for percent in [80, 125, 150] {
            let display = Display::start(1280, 800).unwrap();
            let mut app = demo_with(&display, arguments);
            open(&mut app, "Priya Castellan");
            let before = app.wait_for(WINDOW);
            zoom_to(&mut app, percent);
            let window = app.wait_for(WINDOW);
            assert_eq!((window.width, window.height), (before.width, before.height));
            let composer = fits(&mut app, ".sd-composer");
            assert!(bottom(&window) - bottom(&composer) < 48.0, "{composer:?}");
            let pane = fits(&mut app, ".sd-message-pane");
            assert!(right(&window) - right(&pane) < 24.0, "{pane:?}");
            picture(&mut app, &format!("zoom-{percent}-{}.png", arguments.len()));
        }
    }
}

#[test]
fn what_is_over_the_window_is_inside_it_when_all_is_large() {
    let display = Display::start(1280, 800).unwrap();
    let mut app = demo_with(&display, &[]);
    open(&mut app, "Priya Castellan");
    zoom_to(&mut app, 150);
    for key in ['/', 'n'] {
        display.key(key, Modifiers::CTRL).unwrap();
        fits(&mut app, ".modal");
        picture(&mut app, &format!("zoom-dialog-{}.png", u32::from(key)));
        display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
        app.wait_until(".modal", <[Node]>::is_empty);
    }
    app.happens(&json!({"notice": "hello"}));
    fits(&mut app, ".toast");
    display.resize(800, 800).unwrap();
    app.click(".sd-navigation-toggle").unwrap();
    app.wait_until(".sheet-layer .sd-rail", |rail| {
        rail.first().is_some_and(|rail| rail.x >= 0.0)
    });
    fits(&mut app, ".sheet-layer .sd-rail");
    fits(&mut app, ".sheet-layer .sd-sidebar");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".sheet-layer .sd-rail", <[Node]>::is_empty);
    let window = app.wait_for(WINDOW);
    let buttons = app.find(".sd-chat-header .icon-button").unwrap();
    assert!(buttons.len() > 2);
    for button in &buttons {
        is_inside(button, &window);
    }
    fits(&mut app, ".sd-composer");
    picture(&mut app, "zoom-narrow.png");
}

/// How far apart they are.
fn gap(one: &Node, other: &Node) -> f64 {
    let across = (one.x - right(other)).max(other.x - right(one)).max(0.0);
    let down = (one.y - bottom(other)).max(other.y - bottom(one)).max(0.0);
    across + down
}

/// How far from what it was opened with each of these opens.
fn distances(percent: u32) -> Vec<(&'static str, f64)> {
    let display = Display::start(1280, 800).unwrap();
    let mut app = demo_with(&display, &[]);
    open(&mut app, "Priya Castellan");
    if percent != 100 {
        zoom_to(&mut app, percent);
    }
    let mut distances = Vec::new();
    let mut opens = |app: &mut App<'_>, what: &'static str, from: &Node| {
        distances.push((what, gap(&stands_still(app, what), from)));
    };
    let closes = |app: &mut App<'_>, what: &str| {
        display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
        app.wait_until(what, <[Node]>::is_empty);
    };
    for (button, what) in [
        (".composer-stickers", ".sd-sticker-picker"),
        (".composer-emoji", ".emoji-picker"),
    ] {
        app.click(button).unwrap();
        let from = app.wait_for(button);
        opens(&mut app, what, &from);
        closes(&mut app, what);
    }
    let words = app.find(common::WORDS).unwrap().pop().unwrap();
    app.hover_on(&words).unwrap();
    let bar = app.wait_until(".sd-hover-bar .icon-button", |all| all.len() > 2);
    let more = bar.last().unwrap();
    app.click_on(more, Button::Left).unwrap();
    opens(&mut app, ".menu-list", more);
    closes(&mut app, ".menu-list");
    // A click gives the field the keyboard, wherever that was.
    app.click(COMPOSER).unwrap();
    display.type_text("hello :smi").unwrap();
    app.wait_until(COMPOSER, |field| texts(field) == ["hello :smi"]);
    let field = app.wait_for(COMPOSER);
    opens(&mut app, ".suggestions-list", &field);
    distances
}

/// Compared with those at 100 %, as this display adds the width of a shadow (see
/// `snowdrop_journey`), which grows with the rest.
#[test]
fn what_opens_is_as_near_to_what_opened_it_at_every_zoom() {
    let usual = distances(100);
    for percent in [80, 125] {
        for ((what, now), (_, usual)) in distances(percent).into_iter().zip(&usual) {
            let wanted = usual * f64::from(percent) / 100.0;
            assert!(
                (now - wanted).abs() < 6.0,
                "{what} at {percent}%: {now}, not {wanted}"
            );
        }
    }
}
