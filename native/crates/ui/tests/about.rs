//! What the app is made of, and the keys of Vim mode.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo_with, picture, scroll_until, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TEXTS: &str = ".setting-section .";

fn open_page(app: &mut App<'_>, page: &str) {
    app.display.key(',', Modifiers::CTRL).unwrap();
    app.wait_for(".settings");
    let first = app.find(".settings-item").unwrap().remove(0);
    app.hover_on(&first).unwrap();
    let is_it = |node: &Node| node.text.as_deref() == Some(page) && node.y < 740.0;
    scroll_until(app, 2, ".settings-item .", |all| all.iter().any(is_it));
    // It stands still once it is where it was a moment ago.
    let before = std::cell::Cell::new(None);
    let items = app.wait_until(".settings-item .", |all| {
        let now = all.iter().find(|node| is_it(node)).map(|node| node.y);
        now.is_some() && before.replace(now) == now
    });
    let item = items.iter().find(|node| is_it(node)).unwrap();
    app.click_on(item, Button::Left).unwrap();
    app.wait_until(".settings-page-title", |all| texts(all) == [page]);
}

fn says(app: &mut App<'_>, selector: &str, what: &str) {
    app.wait_until(selector, |all| texts(all).iter().any(|t| t.contains(what)));
}

#[test]
fn the_app_names_what_it_is_made_of() {
    let display = Display::start(1200, 1100).unwrap();
    let mut app = demo_with(&display, &["signal-cli"]);
    open_page(&mut app, "About");
    says(&mut app, ".made-name", "Snowdrop 0.");
    says(
        &mut app,
        TEXTS,
        "Snowdrop runs the signal-cli you installed",
    );
    picture(&mut app, "about.png");

    // The first link after the title is that of the first package.
    display.key(Key::TAB, Modifiers::NONE).unwrap();
    app.wait_until(".made-link .", |all| all[..1].iter().any(|one| one.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    says(&mut app, ".toast .", "Opened https://");

    let title = app.find(".settings-page-title").unwrap().remove(0);
    app.hover_on(&title).unwrap();
    let palettes = |all: &[Node]| {
        all.iter()
            .any(|node| node.y < 300.0 && node.text.as_deref() == Some("Palettes"))
    };
    scroll_until(&mut app, 5, TEXTS, palettes);
    picture(&mut app, "about-palettes.png");
    let lowest = |all: &[Node]| {
        all.iter()
            .any(|node| node.y < 700.0 && node.text.as_deref() == Some("The fine print"))
    };
    scroll_until(&mut app, 20, TEXTS, lowest);
    picture(&mut app, "about-end.png");
}

#[test]
fn the_keys_of_vim_can_be_read_while_it_is_on() {
    let display = Display::start(1200, 1100).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    open_page(&mut app, "Vim keys");
    says(&mut app, ".shortcut-heading", "Navigation");
    picture(&mut app, "vim-keys.png");
}
