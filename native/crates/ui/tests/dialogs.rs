//! The dialogs about spaces, folders and categories, on the demo account, with real keys and
//! clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::thread::sleep;
use std::time::Duration;

use common::{ROW, TITLE, closed, demo, demo_with, focused, item, nth, picture, row, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const MODAL: &str = ".modal";
const FIELD: &str = ".space-top .input";
const TILE: &str = ".rail-item.hue .tile";
/// A little longer than a click beside a dialog is taken for the end of a double-click.
const NOT_STRAY: Duration = Duration::from_millis(450);

fn click(app: &mut App<'_>, node: &Node) {
    app.click_on(node, Button::Left).unwrap();
}

fn opened(app: &mut App<'_>, title: &str) {
    app.wait_until(TITLE, |titles| texts(titles) == [title]);
}

/// Opens the menu of the first space's tile and chooses from it.
fn from_tile(app: &mut App<'_>, entry: &str) {
    let tile = app.find(TILE).unwrap().swap_remove(0);
    app.click_on(&tile, Button::Right).unwrap();
    let entry = item(app, entry);
    click(app, &entry);
}

/// Opens the first space.
fn go_to_space(app: &mut App<'_>) {
    let tile = app.find(TILE).unwrap().swap_remove(0);
    click(app, &tile);
    app.wait_for(".space-button");
}

#[test]
fn a_space_is_made_from_a_chat() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let spaces = app.find(TILE).unwrap().len();
    let chat = app.find(ROW).unwrap().swap_remove(0);
    app.click_on(&chat, Button::Right).unwrap();
    let into = item(&mut app, "Move to space");
    app.hover_on(&into).unwrap();
    let new = item(&mut app, "New space…");
    click(&mut app, &new);
    opened(&mut app, "Create a space");
    // The name has the keyboard, and without one there is nothing to create.
    app.wait_until(FIELD, focused);
    let create = app.find(".button.primary").unwrap().swap_remove(0);
    assert!(!create.enabled);
    display.type_text("Night walks").unwrap();
    app.wait_until(".button.primary", nth(0, |one| one.enabled));
    let hiking = app.find(".picture-choice").unwrap().swap_remove(3);
    click(&mut app, &hiking);
    app.wait_until(".picture-choice.data-checked", |on| on.len() == 1);
    let hue = app.find(".hue-choice").unwrap().swap_remove(6);
    click(&mut app, &hue);
    app.wait_until(".space-preview.hue-7", |shown| shown.len() == 1);
    let picked = app.find(".chip").unwrap().len();
    let rows = app.find(".check-row").unwrap();
    let is_picked = |row: &Node| row.classes.contains(&"data-checked".into());
    click(&mut app, rows.iter().find(|row| !is_picked(row)).unwrap());
    app.wait_until(".chip", |chips| chips.len() == picked + 1);
    picture(&mut app, "create-space.png");
    // At a zoom of 0.9: 40 px high, and a round of 25 px that begins where its label does.
    let icon = app.find(".picture-choice").unwrap().remove(0);
    let hues = app.find(".hue-choice .swatch").unwrap();
    assert!((icon.height - 36.0).abs() < 1.0, "{icon:?}");
    assert!(
        (hues[1].x - hues[0].x - 27.9).abs() < 1.0,
        "{:?}",
        &hues[..2]
    );
    assert!((hues[0].x - icon.x).abs() < 1.0, "{:?} {icon:?}", hues[0]);
    let create = app.find(".button.primary").unwrap().swap_remove(0);
    click(&mut app, &create);
    closed(&mut app);
    app.wait_until(TILE, |tiles| tiles.len() == spaces + 1);
    app.wait_until(ROW, |rows| rows.len() == picked + 1);
}

#[test]
fn the_keyboard_stays_in_a_dialog_and_goes_back_after() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    go_to_space(&mut app);
    app.click(".space-button").unwrap();
    let edit = item(&mut app, "Edit space");
    click(&mut app, &edit);
    opened(&mut app, "Edit space");
    app.wait_until(FIELD, focused);
    // All the way round, and never out of it.
    let mut rounds = 0;
    for _ in 0..80 {
        display.key(Key::TAB, Modifiers::NONE).unwrap();
        for behind in [
            ".rail-item",
            ".tile",
            ".space-button",
            ".chat-row",
            ".icon-button",
        ] {
            let behind = app.find(&format!(".sd-pane-area {behind}")).unwrap();
            assert!(!focused(&behind));
        }
        rounds += usize::from(focused(&app.find(FIELD).unwrap()));
    }
    assert!(rounds > 0, "the name has no focus again");
    // Not a shortcut either: the app behind is not the user's to act on.
    display.key(Key::DOWN, Modifiers::ALT).unwrap();
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    closed(&mut app);
    app.wait_until(".space-button", focused);
    assert!(app.find(common::OPEN_ROW).unwrap().is_empty());
}

#[test]
fn a_click_beside_a_dialog_closes_it_but_not_the_end_of_a_double_click() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    from_tile(&mut app, "Edit space");
    app.wait_for(MODAL);
    display.click(30, 760, Button::Left).unwrap();
    opened(&mut app, "Edit space");
    sleep(NOT_STRAY);
    app.click(TITLE).unwrap();
    opened(&mut app, "Edit space");
    display.click(30, 760, Button::Left).unwrap();
    closed(&mut app);
}

#[test]
fn a_search_is_cleared_before_the_dialog_closes() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    from_tile(&mut app, "Edit space");
    app.wait_for(MODAL);
    let all = app.find(".check-row").unwrap().len();
    app.click(".field.small").unwrap();
    display.type_text("oren").unwrap();
    app.wait_until(".check-row", |rows| rows.len() < all);
    picture(&mut app, "search-chats.png");
    display.type_text("qqq").unwrap();
    app.wait_until(".checklist .nothing", |said| {
        texts(said) == ["Nothing matches “orenqqq”."]
    });
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".check-row", |rows| rows.len() == all);
    app.wait_for(MODAL);
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    closed(&mut app);
}

#[test]
fn a_picked_chat_is_taken_back() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    from_tile(&mut app, "Edit space");
    let chips = app.wait_until(".chip", |chips| !chips.is_empty());
    let remove = app.find(".chip-remove").unwrap().swap_remove(0);
    click(&mut app, &remove);
    app.wait_until(".chip", |now| now.len() == chips.len() - 1);
    // Its button is gone, and the keyboard is still in the dialog.
    app.wait_until(".field.small .input", focused);
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    closed(&mut app);
}

#[test]
fn a_space_is_renamed_with_enter() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    go_to_space(&mut app);
    from_tile(&mut app, "Edit space");
    app.wait_until(FIELD, focused);
    display.key('a', Modifiers::CTRL).unwrap();
    display.type_text("Allotment").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    closed(&mut app);
    app.wait_until(".space-name", |said| texts(said) == ["Allotment"]);
}

#[test]
fn deleting_a_space_starts_on_cancel() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let spaces = app.find(TILE).unwrap().len();
    from_tile(&mut app, "Delete space");
    app.wait_until(".button.ghost", focused);
    picture(&mut app, "delete-space.png");
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    closed(&mut app);
    assert_eq!(app.find(TILE).unwrap().len(), spaces);
    from_tile(&mut app, "Delete space");
    app.click(".button.danger").unwrap();
    closed(&mut app);
    app.wait_until(TILE, |tiles| tiles.len() == spaces - 1);
}

#[test]
fn blocking_asks_first() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let oren = row(&mut app, "Oren Blackwood");
    app.click_on(&oren, Button::Right).unwrap();
    let block = item(&mut app, "Block");
    click(&mut app, &block);
    opened(&mut app, "Block Oren Blackwood?");
    picture(&mut app, "block.png");
    app.click(".button.danger").unwrap();
    closed(&mut app);
    app.click_on(&oren, Button::Right).unwrap();
    item(&mut app, "Unblock");
}

#[test]
fn a_category_gets_a_name() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    go_to_space(&mut app);
    let sections = app.wait_until(".section-toggle .title", |all| !all.is_empty());
    app.click(".space-button").unwrap();
    let create = item(&mut app, "Create category");
    click(&mut app, &create);
    app.wait_until(".modal .input", focused);
    picture(&mut app, "category.png");
    display.type_text("Plans").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    closed(&mut app);
    app.wait_until(".section-toggle .title", |all| {
        all.len() == sections.len() + 1 && texts(all).contains(&"Plans")
    });
}

#[test]
fn a_folder_is_renamed_and_loses_its_colour() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["folder"]);
    let mini = app.wait_until(".mini", |minis| minis.len() == 2);
    app.click_on(&mini[0], Button::Right).unwrap();
    let rename = item(&mut app, "Rename and recolour…");
    click(&mut app, &rename);
    opened(&mut app, "Edit folder");
    let hues = app.wait_until(".hue-choice", |hues| hues.len() == 13);
    // On two lines: the dialog is narrow.
    assert!(hues[12].y > hues[0].y);
    click(&mut app, &hues[3]);
    app.wait_until(
        ".hue-choice",
        nth(3, |one| one.classes.contains(&"data-checked".into())),
    );
    // As any radio buttons, the arrows choose among them.
    for _ in 0..3 {
        display.key(Key::LEFT, Modifiers::NONE).unwrap();
    }
    app.wait_until(
        ".hue-choice",
        nth(0, |one| {
            one.focused && one.classes.contains(&"data-checked".into())
        }),
    );
    picture(&mut app, "folder.png");
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    closed(&mut app);
}

#[test]
fn a_dialog_stays_until_what_it_asked_is_done() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["slow"]);
    let oren = row(&mut app, "Oren Blackwood");
    app.click_on(&oren, Button::Right).unwrap();
    let block = item(&mut app, "Block");
    click(&mut app, &block);
    opened(&mut app, "Block Oren Blackwood?");
    sleep(NOT_STRAY);
    app.click(".button.danger").unwrap();
    app.wait_until(".button.data-busy", |buttons| buttons.len() == 2);
    // Neither key nor click takes it away now.
    for selector in [".modal-close", ".button.ghost"] {
        let button = app.wait_for(selector);
        app.click_at(button.middle(), Button::Left).unwrap();
    }
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    display.click(30, 760, Button::Left).unwrap();
    app.wait_until(".button.data-busy", |buttons| buttons.len() == 2);
    closed(&mut app);
}

#[test]
fn a_dialog_says_what_went_wrong_and_can_be_tried_again() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["offline"]);
    let oren = row(&mut app, "Oren Blackwood");
    app.click_on(&oren, Button::Right).unwrap();
    let block = item(&mut app, "Block");
    click(&mut app, &block);
    opened(&mut app, "Block Oren Blackwood?");
    app.click(".button.danger").unwrap();
    app.wait_until(".modal .error", |said| {
        texts(said) == ["Couldn't block them. Check the connection and try again."]
    });
    app.wait_until(".button.data-busy", <[Node]>::is_empty);
    picture(&mut app, "block-failed.png");
    app.click(".button.ghost").unwrap();
    closed(&mut app);
}
