//! The page about the connection, and the way out, on a demo that can pass for the real thing.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::Cell;

use common::{TITLE, demo_with, is_in_sight, nth, picture, texts};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const LABELS: &str = ".setting-section .";
const RAIL: &str = ".sd-rail";

/// Presses the button that says so, once it stands still.
fn press(app: &mut App<'_>, selector: &str, label: &str) {
    let is_it = |node: &&Node| node.text.as_deref() == Some(label) && node.enabled;
    let before = Cell::new(None);
    let all = app.wait_until(selector, |all| {
        let now = all.iter().find(is_it).map(|node| (node.x, node.y));
        now.is_some() && before.replace(now) == now
    });
    let button = all.iter().find(is_it).unwrap();
    app.click_on(button, Button::Left).unwrap();
}

fn says(app: &mut App<'_>, selector: &str, what: &str) {
    app.wait_until(selector, |all| texts(all).iter().any(|t| t.contains(what)));
}

/// What is said about a setting in pieces, as one text.
fn says_whole(app: &mut App<'_>, what: &str) {
    app.wait_until(".setting-pieces .", |all| {
        texts(all).concat().contains(what)
    });
}

fn connection<'a>(display: &'a Display, arguments: &[&str]) -> App<'a> {
    let mut app = demo_with(display, arguments);
    open_page(&mut app);
    app
}

fn open_page(app: &mut App<'_>) {
    app.display.key(',', Modifiers::CTRL).unwrap();
    app.wait_for(".settings");
    let first = app.find(".settings-item").unwrap().remove(0);
    app.hover_on(&first).unwrap();
    let is_it = |node: &Node| node.text.as_deref() == Some("Connection") && is_in_sight(node);
    app.scroll_until(1, ".settings-item .", |all| all.iter().any(is_it));
    press(app, ".settings-item .", "Connection");
    app.wait_until(".settings-page-title", |all| texts(all) == ["Connection"]);
}

#[test]
fn another_connection_is_tried_and_then_applied() {
    let display = Display::start(1200, 1100).unwrap();
    let mut app = connection(&display, &["signal-cli"]);
    says_whole(&mut app, "Now using the demo: Connected");
    says(&mut app, LABELS, "Simulated activity");
    picture(&mut app, "connection.png");

    press(&mut app, ".segment .", "signal-cli");
    says(
        &mut app,
        ".setting-note .",
        "Snowdrop will run the one on your PATH.",
    );
    says(&mut app, ".setting-note .", "Not downloaded yet.");
    press(&mut app, ".setting-section .button .", "Download");
    says(
        &mut app,
        ".setting-note .",
        "signal-cli 0.14.1 — ~/signal-cli",
    );
    press(
        &mut app,
        ".setting-section .field .",
        "Find signal-cli automatically",
    );
    display.type_text("/opt/signal-cli").unwrap();
    says(
        &mut app,
        ".setting-note .",
        "Snowdrop will run /opt/signal-cli.",
    );
    picture(&mut app, "connection-signal-cli.png");

    // It is not lost with the page.
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".settings", <[Node]>::is_empty);
    open_page(&mut app);
    app.wait_for(".unsaved-bar");
    press(&mut app, ".segment .", "External daemon");
    says(&mut app, LABELS, "Daemon address");
    press(&mut app, ".setting-section .button .", "Test");
    says(&mut app, ".setting-note .", "works, with 1 account.");
    picture(&mut app, "connection-external.png");

    press(&mut app, ".unsaved-buttons .button .", "Apply and reload");
    says(&mut app, TITLE, "Reload Snowdrop?");
    picture(&mut app, "connection-reload.png");
    press(&mut app, ".modal .button .", "Reload now");
    app.wait_until(".settings", <[Node]>::is_empty);
    app.wait_for(".demo-tidy");
    app.wait_for(".demo-ready");
    open_page(&mut app);
    says_whole(&mut app, "Now using signal-cli: Connected");
    says(&mut app, LABELS, "Daemon address");
}

#[test]
fn a_change_is_taken_back() {
    let display = Display::start(1200, 1100).unwrap();
    let mut app = connection(&display, &["signal-cli"]);
    press(&mut app, ".segment .", "signal-cli");
    app.wait_for(".unsaved-bar");
    press(&mut app, ".unsaved-buttons .button .", "Discard changes");
    app.wait_until(".unsaved-bar", <[Node]>::is_empty);
    // The keyboard goes on from the choice that is chosen again.
    app.wait_until(".segment", |all| {
        let mut focused = all.iter().filter(|one| one.focused);
        focused.all(|one| one.classes.iter().any(|class| class == "data-checked"))
            && all.iter().any(|one| one.focused)
    });
    says(&mut app, LABELS, "Simulated activity");
}

#[test]
fn the_demo_is_left_from_the_menu_or_the_settings() {
    let display = Display::start(1200, 1100).unwrap();
    let mut app = connection(&display, &[]);
    says(&mut app, LABELS, "Leave the demo");
    press(&mut app, ".setting-section .button .", "Leave demo…");
    says(&mut app, TITLE, "Leave the demo?");
    app.wait_until(".modal .button", |all| all.iter().any(|one| one.focused));
    picture(&mut app, "sign-out-demo.png");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    app.wait_until(".settings", nth(0, |_| true));
    press(&mut app, ".setting-section .button .", "Leave demo…");
    press(&mut app, ".modal .button .", "Leave demo");
    app.wait_until(".settings", <[Node]>::is_empty);
    app.wait_for(".demo-tidy");
}

#[test]
fn a_real_account_is_signed_out_and_what_stays_is_named() {
    let display = Display::start(1200, 1100).unwrap();
    let mut app = connection(&display, &["account", "encrypted", "stubborn"]);
    says_whole(&mut app, "Signed in as Juniper Hale.");
    let title = app.find(".settings-page-title").unwrap().remove(0);
    app.hover_on(&title).unwrap();
    app.scroll_until(3, ".setting-section .button .", |all| {
        let is_it = |node: &Node| node.text.as_deref() == Some("Sign out…") && is_in_sight(node);
        all.iter().any(is_it)
    });
    press(&mut app, ".setting-section .button .", "Sign out…");
    says(&mut app, TITLE, "Sign out of Signal on this computer?");
    says(&mut app, ".modal .", "Currently signed in as Juniper Hale.");
    picture(&mut app, "sign-out.png");
    press(&mut app, ".modal .button .", "Sign out");
    says(&mut app, TITLE, "Restart Snowdrop to finish");
    says(&mut app, ".modal .", "permission denied");
    app.wait_until(".modal .button", |all| all.iter().any(|one| one.focused));
    picture(&mut app, "sign-out-done.png");
    // There is no way back.
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".modal .data-busy", |all| !all.is_empty());
    says(&mut app, TITLE, "Restart Snowdrop to finish");
}

#[test]
fn the_demo_forgets_its_drafts_and_keeps_the_settings() {
    let display = Display::start(1200, 1100).unwrap();
    let mut app = common::demo(&display);
    let usual = app.wait_for(RAIL).width;
    display.key('-', Modifiers::CTRL).unwrap();
    let is_smaller = |rail: &[Node]| rail.len() == 1 && rail[0].width < usual;
    app.wait_until(RAIL, is_smaller);
    common::open(&mut app, "Priya Castellan");
    app.click(common::COMPOSER).unwrap();
    display.type_text("an unsent thought").unwrap();
    app.wait_until(common::COMPOSER, |field| {
        texts(field) == ["an unsent thought"]
    });
    press(
        &mut app,
        ".sd-demo-banner .button .",
        "Use your Signal account",
    );
    app.wait_for(".demo-tidy");
    press(
        &mut app,
        ".welcome-demo .",
        "Not ready to link? Try the demo first",
    );
    app.wait_for(".demo-ready");
    common::open(&mut app, "Priya Castellan");
    app.wait_until(common::COMPOSER, |field| texts(field) == [""]);
    app.wait_until(RAIL, is_smaller);
}

#[test]
fn a_full_disk_keeps_the_user_in_the_demo_and_says_so() {
    let display = Display::start(1200, 1100).unwrap();
    let mut app = connection(&display, &[]);
    app.happens(&json!({"what": "disk_full"}));
    press(&mut app, ".setting-section .button .", "Leave demo…");
    press(&mut app, ".modal .button .", "Leave demo");
    app.wait_until(".modal .error", |all| !all.is_empty());
    picture(&mut app, "sign-out-full.png");
    assert!(app.find(".welcome-choice").unwrap().is_empty());
}
