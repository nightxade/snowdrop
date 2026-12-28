//! The settings: where the keyboard goes when a control has nothing more to do or the window gets
//! narrow, and what is said once or not at all.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{a_while, demo, focused, has_focus, keeps_focus, nth, press, texts};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const DIALOG: &str = ".modal";
const TITLE: &str = ".modal-header .title";
const RESET: &str = ".recorder-reset .icon-button";

fn key(app: &App<'_>, key: impl Into<Key>) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

fn with_ctrl(app: &App<'_>, key: impl Into<Key>) {
    app.display.key(key, Modifiers::CTRL).unwrap();
}

#[track_caller]
fn titled(app: &mut App<'_>, title: &str) {
    app.wait_until(TITLE, |titles| texts(titles) == [title]);
}

#[track_caller]
fn closed(app: &mut App<'_>) {
    app.wait_until(DIALOG, <[Node]>::is_empty);
}

/// Opens a page of the settings.
fn settings(app: &mut App<'_>, page: &str) {
    with_ctrl(app, ',');
    app.wait_for(".settings");
    press(app, ".settings-item", page);
    app.wait_until(".settings-page-title", |all| texts(all) == [page]);
}

#[test]
fn the_settings_of_a_narrow_window_are_searched_and_left() {
    let display = Display::start(600, 800).unwrap();
    let mut app = demo(&display);
    app.wait_until(".sheet-layer .sd-rail", |rail| {
        rail.iter().any(|r| r.x >= 0.0)
    });
    key(&app, Key::ESCAPE);
    app.wait_until(".sheet-layer .sd-rail", <[Node]>::is_empty);
    // Nothing opened it, but there is a button that does.
    keeps_focus(&mut app, ".sd-navigation-toggle");
    with_ctrl(&app, ',');
    app.wait_for(".settings");
    has_focus(&mut app, ".settings-list .field .");
    display.type_text("theme").unwrap();
    app.wait_for(".settings-found");
    let field = ".settings-list .field .";
    app.wait_until(field, |all| focused(all) && texts(all).contains(&"theme"));
    key(&app, Key::ESCAPE);
    app.wait_until(".settings-found", <[Node]>::is_empty);
    key(&app, Key::ESCAPE);
    app.wait_until(".settings", <[Node]>::is_empty);
    keeps_focus(&mut app, ".sd-navigation-toggle");
}

#[test]
fn a_shortcut_that_would_stop_the_buttons_is_not_taken() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    with_ctrl(&app, ',');
    app.wait_for(".settings");
    has_focus(&mut app, ".settings-list .field .");
    display.type_text("open settings").unwrap();
    app.wait_until(".setting-label", |all| {
        texts(all).first() == Some(&"Open settings")
    });
    let recorder = app.find(".recorder").unwrap().swap_remove(0);
    app.click_on(&recorder, Button::Left).unwrap();
    app.wait_for(".recorder-listens");
    key(&app, Key::ENTER);
    app.wait_until(".settings .", |all| {
        texts(all)
            .iter()
            .any(|text| text.contains("Enter, Space and plain keys"))
    });
}

#[test]
fn ones_own_name_follows_the_phone_until_it_is_edited() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    with_ctrl(&app, ',');
    app.wait_for(".settings");
    press(&mut app, ".settings-item", "My profile");
    let fields = ".profile-form .field .input";
    app.wait_until(fields, nth(0, |one| one.text.as_deref() == Some("Juniper")));
    app.happens(&json!({"what": "renamed", "who": "me", "name": "Phone Renamed"}));
    app.wait_until(fields, nth(0, |one| one.text.as_deref() == Some("Phone")));
    assert_eq!(app.find(".unsaved-bar").unwrap(), []);
    // A change that does not get through can be tried again from the field.
    let first = app.find(fields).unwrap().swap_remove(0);
    app.click_on(&first, Button::Left).unwrap();
    app.wait_until(fields, nth(0, |one| one.focused));
    display.type_text("x").unwrap();
    app.wait_for(".unsaved-bar");
    app.happens(&json!({"what": "gone"}));
    key(&app, Key::ENTER);
    app.wait_until(".settings .", |all| {
        texts(all)
            .iter()
            .any(|text| text.contains("Check your connection"))
    });
    keeps_focus(&mut app, ".settings .");
}

#[test]
fn a_page_has_the_focus_when_the_list_of_pages_goes() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    settings(&mut app, "Accessibility");
    has_focus(&mut app, ".settings-item");
    display.resize(600, 800).unwrap();
    app.wait_until(".settings-item", <[Node]>::is_empty);
    keeps_focus(&mut app, ".settings-page-heading");
}

#[test]
fn the_recorder_has_the_focus_after_a_reset_or_a_refusal() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    settings(&mut app, "Keybinds");
    let record = |app: &mut App<'_>, key: char| {
        let first = app.find(".recorder").unwrap().swap_remove(0);
        app.click_on(&first, Button::Left).unwrap();
        app.wait_for(".recorder-listens");
        app.display.key(key, Modifiers::CTRL).unwrap();
    };
    // Another command has that one, and keeps it.
    record(&mut app, ',');
    app.wait_for(".shortcut-question");
    press(&mut app, ".shortcut-question .button", "Cancel");
    app.wait_until(".shortcut-question", <[Node]>::is_empty);
    keeps_focus(&mut app, ".recorder");
    // Nobody has this one.
    record(&mut app, 'j');
    let reset = app.wait_until(RESET, |all| all.len() == 1);
    app.click_on(&reset[0], Button::Left).unwrap();
    app.wait_until(RESET, <[Node]>::is_empty);
    keeps_focus(&mut app, ".recorder");
    // All of them at once.
    record(&mut app, 'j');
    app.wait_for(RESET);
    press(&mut app, ".settings .button", "Reset all");
    titled(&mut app, "Reset all shortcuts?");
    has_focus(&mut app, ".modal .button");
    key(&app, Key::TAB);
    key(&app, Key::ENTER);
    closed(&mut app);
    app.wait_until(RESET, <[Node]>::is_empty);
    keeps_focus(&mut app, ".settings .");
}

#[test]
fn vim_is_introduced_once() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    settings(&mut app, "Plugins");
    app.click(".plugins .field").unwrap();
    has_focus(&mut app, ".plugins .field .");
    display.type_text("vim").unwrap();
    app.wait_until(".plugin-card", |cards| cards.len() == 1);
    let switch = ".plugin-card .switch-row";
    let on = |cards: &[Node]| cards[0].classes.iter().any(|class| class == "data-on");
    let greeted = |all: &[Node]| {
        texts(all)
            .iter()
            .any(|says| says.starts_with("Vim mode on"))
    };
    app.click(switch).unwrap();
    app.wait_until(".toast .title", greeted);
    app.click(".plugin-head .icon-button").unwrap();
    titled(&mut app, "Vim Mode");
    let switches = app.find(".modal .switch-row").unwrap();
    app.click_on(&switches[0], Button::Left).unwrap();
    press(&mut app, ".modal .button", "Reset to defaults");
    press(&mut app, ".modal .button.danger", "Reset");
    titled(&mut app, "Vim Mode");
    // The button has nothing to reset any more.
    keeps_focus(&mut app, ".modal .");
    key(&app, Key::ESCAPE);
    closed(&mut app);
    app.wait_until(".toast .title", |all| !greeted(all));
    app.click(switch).unwrap();
    app.wait_until(".plugin-card", |cards| !on(cards));
    app.click(switch).unwrap();
    app.wait_until(".plugin-card", on);
    a_while();
    assert!(!greeted(&app.find(".toast .title").unwrap()));
}
