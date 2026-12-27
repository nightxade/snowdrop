//! The settings of the demo account, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, picture, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const ITEM: &str = ".settings-item .";
const TITLE: &str = ".settings-page-title";
const LABEL: &str = ".setting-label";

fn is_focused(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| node.focused)
}

fn key(app: &App<'_>, key: Key) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

fn settings(app: &mut App<'_>) {
    app.display.key(',', Modifiers::CTRL).unwrap();
    app.wait_for(".settings");
}

fn titled(app: &mut App<'_>, titles: &[&str]) {
    app.wait_until(TITLE, |nodes| texts(nodes) == titles);
}

fn go(app: &mut App<'_>, page: &str) {
    let items = app.find(ITEM).unwrap();
    let item = items.iter().find(|node| node.text.as_deref() == Some(page));
    app.click_on(item.unwrap(), Button::Left).unwrap();
    titled(app, &[page]);
}

/// The control of the setting called `label`.
fn control(app: &mut App<'_>, label: &str, class: &str) -> Node {
    let labels = app.wait_until(LABEL, |nodes| texts(nodes).contains(&label));
    let label = labels.iter().find(|n| n.text.as_deref() == Some(label));
    let y = label.unwrap().y;
    let mut controls = app.find(class).unwrap();
    // Beside it, or just below.
    controls.retain(|one| one.y + one.height > y);
    controls.sort_by(|a, b| a.y.total_cmp(&b.y));
    controls.swap_remove(0)
}

#[test]
fn a_page_is_chosen_searched_for_and_left() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    titled(&mut app, &["Appearance"]);
    app.wait_until(".settings-list .field .", is_focused);
    picture(&mut app, "settings-appearance.png");

    go(&mut app, "Behaviour");
    picture(&mut app, "settings-behaviour.png");
    let switch = control(&mut app, "Markdown formatting", ".switch-row");
    let was = switch.classes.contains(&"data-checked".to_owned());
    app.click_on(&switch, Button::Left).unwrap();
    app.wait_until(".switch-row", |all| {
        let there = all.iter().find(|one| (one.y - switch.y).abs() < 1.0);
        there.is_some_and(|one| one.classes.contains(&"data-checked".to_owned()) != was)
    });

    app.click(".settings-list .field").unwrap();
    app.wait_until(".settings-list .field .", is_focused);
    display.type_text("accent").unwrap();
    app.wait_for(".settings-found");
    app.wait_until(LABEL, |all| texts(all).contains(&"Accent colour"));
    app.wait_until(LABEL, |all| !texts(all).contains(&"Clock"));
    picture(&mut app, "settings-found.png");
    display.type_text("zzz").unwrap();
    let nothing = |all: &[Node]| texts(all) == ["No settings match “accentzzz”"];
    app.wait_until(".settings-nothing-title", nothing);

    // First the search goes, then the settings.
    key(&app, Key::ESCAPE);
    titled(&mut app, &["Behaviour"]);
    key(&app, Key::ESCAPE);
    app.wait_until(".settings", <[Node]>::is_empty);
}

#[test]
fn the_look_follows_what_is_chosen() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    app.click(".theme-picker").unwrap();
    let cards = app.wait_until(".theme-card", |cards| cards.len() > 4);
    picture(&mut app, "settings-themes.png");
    let beside = cards.iter().filter(|c| (c.y - cards[0].y).abs() < 1.0);
    assert!(beside.count() > 1);
    let is_on = |node: &Node| node.classes.contains(&"data-checked".to_owned());
    assert!(is_on(&cards[0]));
    app.click_on(&cards[1], Button::Left).unwrap();
    app.wait_until(".theme-card", |cards| !is_on(&cards[0]) && is_on(&cards[1]));
    picture(&mut app, "settings-other-theme.png");
    app.click(".theme-picker").unwrap();
    app.wait_until(".theme-card", <[Node]>::is_empty);

    let dots = app.wait_until(".hue-choice", |dots| dots.len() > 3);
    app.click_on(&dots[2], Button::Left).unwrap();
    app.wait_until(".hue-choice", |dots| is_on(&dots[2]));
    // "Use the theme's accent" goes with the press, and the keyboard stays near.
    let reset = app.wait_for(".setting-row .button.small");
    app.click_on(&reset, Button::Left).unwrap();
    app.wait_until(".setting-row .button.small", <[Node]>::is_empty);
    app.wait_until(".colour-picker", is_focused);
}

#[test]
fn a_narrow_window_has_a_screen_for_the_list_and_one_for_a_page() {
    let display = Display::start(600, 800).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    app.wait_until(TITLE, <[Node]>::is_empty);
    picture(&mut app, "settings-narrow-list.png");
    go(&mut app, "Accessibility");
    app.wait_until(".settings-page-heading", is_focused);
    app.wait_until(ITEM, <[Node]>::is_empty);
    picture(&mut app, "settings-narrow-page.png");
    app.click(".settings-bar .settings-back").unwrap();
    app.wait_until(".settings-item", is_focused);
    app.click(".settings-list .field").unwrap();
    app.wait_until(".settings-list .field .", is_focused);
    display.type_text("motion").unwrap();
    titled(&mut app, &["Accessibility"]);
    app.wait_until(".settings-list .field .", is_focused);
    picture(&mut app, "settings-narrow-found.png");
}
