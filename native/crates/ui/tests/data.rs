//! The page about what is stored, on made-up messages.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::Cell;
use std::fs;

use common::{demo_with, nth, picture, scroll_until, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TITLE: &str = ".modal-header .title";
const FIELDS: &str = ".modal .field .";

/// Presses the button that says so, once it stands still.
fn press(app: &mut App<'_>, within: &str, label: &str) {
    let selector = format!("{within} .button .");
    let is_it = |node: &&Node| node.text.as_deref() == Some(label) && node.enabled;
    let before = Cell::new(None);
    let all = app.wait_until(&selector, |all| {
        let now = all.iter().find(is_it).map(|node| (node.x, node.y));
        now.is_some() && before.replace(now) == now
    });
    let button = all.iter().find(is_it).unwrap();
    app.click_on(button, Button::Left).unwrap();
}

fn says(app: &mut App<'_>, selector: &str, what: &str) {
    app.wait_until(selector, |all| texts(all).iter().any(|t| t.contains(what)));
}

fn closed(app: &mut App<'_>) {
    app.wait_until(".modal", <[Node]>::is_empty);
}

fn data<'a>(display: &'a Display, arguments: &[&str]) -> App<'a> {
    let mut app = demo_with(display, arguments);
    open_page(&mut app);
    app
}

fn open_page(app: &mut App<'_>) {
    app.display.key(',', Modifiers::CTRL).unwrap();
    app.wait_for(".settings");
    let items = app.find(".settings-item .").unwrap();
    let is_it = |node: &&Node| node.text.as_deref() == Some("Data & storage");
    app.click_on(items.iter().find(is_it).unwrap(), Button::Left)
        .unwrap();
    says(app, ".setting-heading", "Diagnostics");
}

fn ask_to_reset(app: &mut App<'_>) {
    let heading = app.find(".setting-heading").unwrap().remove(0);
    app.hover_on(&heading).unwrap();
    // A page of its own height ends with this row.
    let is_there = |node: &Node| node.text.as_deref() == Some("Reset…") && node.y < 720.0;
    scroll_until(app, 3, ".setting-section .button .", |all| {
        all.iter().any(is_there)
    });
    press(app, ".setting-section", "Reset…");
    says(app, TITLE, "Reset all settings?");
}

fn exported(display: &Display) -> Vec<String> {
    let folder = display.folder().join("downloads");
    let files = fs::read_dir(folder).map(|all| {
        all.map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect()
    });
    files.unwrap_or_default()
}

#[test]
fn history_is_exported_sealed_or_in_the_open() {
    let display = Display::start(1200, 1100).unwrap();
    let mut app = data(&display, &["encrypted"]);
    says(&mut app, ".setting-section .", "3.0 GB of about 12 GB");
    picture(&mut app, "data.png");
    press(&mut app, ".setting-section", "Copy");
    says(&mut app, ".setting-note .", "Copied.");
    press(&mut app, ".setting-section", "Export…");
    says(&mut app, TITLE, "Export message history");
    app.wait_until(FIELDS, nth(0, |field| field.focused));
    display.type_text("short").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    says(&mut app, ".modal .hint", "Use at least 8 characters.");
    picture(&mut app, "data-export-short.png");
    display.type_text(" no more").unwrap();
    display.key(Key::TAB, Modifiers::NONE).unwrap();
    app.wait_until(FIELDS, nth(1, |field| field.focused));
    display.type_text("short no more").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    closed(&mut app);
    says(&mut app, ".toast .", "Exported ");
    assert_eq!(
        exported(&display),
        ["snowdrop-history-2026-09-30.snowdrop-export"]
    );

    press(&mut app, ".setting-section", "Export…");
    app.wait_until(FIELDS, nth(0, |field| field.focused));
    let kinds = app.find(".modal .segment").unwrap();
    app.click_on(&kinds[1], Button::Left).unwrap();
    says(&mut app, ".modal .button .", "Export unencrypted");
    app.wait_until(FIELDS, <[Node]>::is_empty);
    picture(&mut app, "data-export-plain.png");
    press(&mut app, ".modal", "Export unencrypted");
    closed(&mut app);
    app.wait_until(".toast", |all| all.len() == 2);
    let mut files = exported(&display);
    files.sort();
    assert_eq!(files[0], "snowdrop-history-2026-09-30.json");
    assert_eq!(files.len(), 2);
}

#[test]
fn resetting_starts_the_app_over() {
    let display = Display::start(1200, 1100).unwrap();
    let mut app = data(&display, &[]);
    says(
        &mut app,
        ".setting-section .",
        "Storage use isn’t available here.",
    );
    says(&mut app, ".setting-section .", "None");
    ask_to_reset(&mut app);
    picture(&mut app, "data-reset.png");
    press(&mut app, ".modal", "Reset settings");
    app.wait_until(".settings", <[Node]>::is_empty);
    app.wait_for(".demo-ready");
    picture(&mut app, "data-reset-done.png");
    // The new window is all there, keys included.
    display.key(',', Modifiers::CTRL).unwrap();
    app.wait_for(".settings");
}

/// What held on to it would hold a whole account in memory, and go on hearing of changes.
#[test]
fn nothing_is_left_of_the_app_before() {
    let display = Display::start(1200, 1100).unwrap();
    let mut app = demo_with(&display, &["encrypted", "plugins"]);
    for (key, modifiers) in [('k', Modifiers::CTRL), ('/', Modifiers::CTRL)] {
        display.key(key, modifiers).unwrap();
        app.wait_for(".modal");
        display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
        closed(&mut app);
    }
    display.key(',', Modifiers::CTRL).unwrap();
    app.wait_for(".settings");
    let pages: Vec<_> = app.find(".settings-item .").unwrap();
    let pages: Vec<_> = pages.into_iter().filter_map(|page| page.text).collect();
    assert!(pages.len() >= 13, "{pages:?}");
    let first = app.find(".settings-item").unwrap().remove(0);
    app.hover_on(&first).unwrap();
    for page in pages {
        let is_it = |node: &&Node| node.text.as_ref() == Some(&page) && node.y < 740.0;
        scroll_until(&mut app, 1, ".settings-item .", |all| {
            all.iter().any(|node| is_it(&node))
        });
        let items = app.find(".settings-item .").unwrap();
        let item = items.iter().find(is_it).unwrap();
        app.click_on(item, Button::Left).unwrap();
        app.wait_until(".settings-page-title", |all| texts(all) == [&*page]);
    }
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".settings", <[Node]>::is_empty);

    open_page(&mut app);
    ask_to_reset(&mut app);
    press(&mut app, ".modal", "Reset settings");
    app.wait_for(".demo-tidy");
}
