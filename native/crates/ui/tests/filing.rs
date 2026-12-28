//! Chats, categories, folders and spaces that are moved, put away or deleted with the keyboard:
//! what it was on goes, and it goes on beside that.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{
    ITEM, OPEN_ROW, ROW, demo, demo_with, first_space, focus_is_somewhere, item, narrow, open, row,
    texts, wide,
};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TITLES: &str = ".sd-conversation-row .title";
const BUTTONS: &str = ".chat-row";
const SPACES: &str = ".rail-item.hue .tile";
const DRAWER: &str = ".sheet-layer .sd-rail";

fn key(app: &App<'_>, key: impl Into<Key>) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

/// Opens the menu of what has the focus and takes one of its entries, all with the keys.
fn choose(app: &mut App<'_>, entries: &[&str]) {
    app.display.key(Key::F10, Modifiers::SHIFT).unwrap();
    for (at, entry) in entries.iter().enumerate() {
        go_to(app, entry);
        key(
            app,
            if at + 1 < entries.len() {
                Key::RIGHT
            } else {
                Key::ENTER
            },
        );
    }
    app.wait_until(".menu-list", <[Node]>::is_empty);
}

fn go_to(app: &mut App<'_>, entry: &str) {
    item(app, entry);
    for _ in 0..30 {
        let before = app.wait_until(ITEM, |items| items.iter().any(|item| item.focused));
        if item(app, entry).focused {
            return;
        }
        key(app, Key::DOWN);
        app.wait_until(ITEM, |items| items != before);
    }
    panic!("the keys do not come to {entry}");
}

/// Opens a chat, whose row has the focus then.
fn stand_on(app: &mut App<'_>, title: &str) {
    open(app, title);
    has_focus(app, title);
}

#[track_caller]
fn has_focus(app: &mut App<'_>, title: &str) {
    let place = row(app, title);
    app.wait_until(BUTTONS, |all| {
        let on = all.iter().find(|node| node.focused);
        on.is_some_and(|on| on.y >= place.y - 1.0 && on.y < place.y + place.height)
    });
}

fn titles(app: &mut App<'_>) -> Vec<String> {
    let all = app.find(TITLES).unwrap();
    texts(&all).into_iter().map(str::to_owned).collect()
}

fn is_gone(app: &mut App<'_>, title: &str) {
    app.wait_until(TITLES, |all| !texts(all).contains(&title));
}

fn space(app: &mut App<'_>, at: usize) -> Node {
    let tile = app.find(SPACES).unwrap().swap_remove(at);
    app.click_on(&tile, Button::Left).unwrap();
    app.wait_for(".space-name");
    tile
}

fn archive_with_the_pointer(app: &mut App<'_>, title: &str) {
    let on = row(app, title);
    app.hover_on(&on).unwrap();
    // The last of the buttons that come up over the row.
    let is_there = |button: &Node| button.y >= on.y && button.y < on.y + on.height;
    let buttons = app.wait_until(".row-actions .icon-button", |all| all.iter().any(is_there));
    let last = buttons.into_iter().rfind(is_there).unwrap();
    app.click_on(&last, Button::Left).unwrap();
}

#[test]
fn a_chat_that_is_put_away_leaves_the_focus_to_the_next() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let before = titles(&mut app);
    let at = before
        .iter()
        .position(|t| t == "Allotment Plot 14")
        .unwrap();
    stand_on(&mut app, "Allotment Plot 14");
    choose(&mut app, &["Archive"]);
    is_gone(&mut app, "Allotment Plot 14");
    has_focus(&mut app, &before[at + 1]);
    // The last one leaves it to the one before.
    let last = before.last().unwrap();
    stand_on(&mut app, last);
    choose(&mut app, &["Archive"]);
    is_gone(&mut app, last);
    has_focus(&mut app, &before[before.len() - 2]);
}

#[test]
fn a_chat_put_away_in_the_drawer_leaves_the_focus_there() {
    let display = Display::start(560, 700).unwrap();
    let mut app = demo(&display);
    app.wait_until(DRAWER, |rail| rail.iter().any(|rail| rail.x >= 0.0));
    app.wait_until(BUTTONS, |all| !all.is_empty());
    common::tab_to(&mut app, BUTTONS, |all| all.iter().any(|row| row.focused));
    let before = titles(&mut app);
    choose(&mut app, &["Archive"]);
    is_gone(&mut app, &before[0]);
    has_focus(&mut app, &before[1]);
    app.wait_for(DRAWER);
}

#[test]
fn a_chat_put_away_while_the_list_holds_still_goes_at_once() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["catching-up"]);
    let mut before = titles(&mut app);
    app.happens(&json!({"what": "message", "chat": "dm-ines", "text": "new", "count": 3}));
    archive_with_the_pointer(&mut app, "Oren Blackwood");
    is_gone(&mut app, "Oren Blackwood");
    before.retain(|title| title != "Oren Blackwood");
    assert_eq!(titles(&mut app), before);
}

#[test]
fn a_chat_moved_to_a_space_stays_open_and_is_there() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    stand_on(&mut app, "Book Nook");
    choose(&mut app, &["Move to space", "🏡  Family"]);
    is_gone(&mut app, "Book Nook");
    focus_is_somewhere(&mut app);
    let shown = app.wait_for(".chat-title-text");
    assert_eq!(shown.text.as_deref(), Some("Book Nook"));
    space(&mut app, 2);
    app.wait_until(OPEN_ROW, |open| texts(open) == ["Book Nook"]);
    // And back.
    stand_on(&mut app, "Book Nook");
    choose(&mut app, &["Move to space", "Remove from space"]);
    is_gone(&mut app, "Book Nook");
    focus_is_somewhere(&mut app);
    app.click(".rail-item.accent .tile").unwrap();
    app.wait_until(OPEN_ROW, |open| texts(open) == ["Book Nook"]);
}

#[test]
fn a_chat_moved_to_another_category_keeps_the_focus() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    space(&mut app, 1);
    stand_on(&mut app, "Crux · Gear Swap");
    let before = row(&mut app, "Crux · Gear Swap").y;
    choose(&mut app, &["Move to category", "Trips"]);
    app.wait_until(TITLES, |all| {
        let it = all
            .iter()
            .find(|t| t.text.as_deref() == Some("Crux · Gear Swap"));
        it.is_some_and(|it| it.y > before + 20.0)
    });
    has_focus(&mut app, "Crux · Gear Swap");
}

#[test]
fn a_category_that_is_deleted_leaves_its_chats_and_the_focus() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    first_space(&mut app);
    let before = titles(&mut app).len();
    common::tab_to(&mut app, BUTTONS, |all| all.iter().any(|row| row.focused));
    key(&app, Key::HOME);
    app.wait_until(".section-toggle", |all| all[0].focused);
    choose(&mut app, &["Delete category"]);
    app.wait_until(".section-toggle", |all| all.len() == 1);
    assert_eq!(titles(&mut app).len(), before);
    focus_is_somewhere(&mut app);
}

#[test]
fn a_closed_category_without_rows_is_still_reached_with_tab() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let tile = space(&mut app, 2);
    app.click_on(&tile, Button::Right).unwrap();
    let read = item(&mut app, "Mark all as read");
    app.click_on(&read, Button::Left).unwrap();
    app.wait_until(".sd-conversation-row.data-unread", <[Node]>::is_empty);
    // A pinned one stays in view.
    app.wait_until(".sd-conversation-row.data-pinned", |all| all.len() == 1);
    app.click(".section-toggle").unwrap();
    app.wait_until(TITLES, |all| texts(all) == ["Hale Family"]);
    app.click(".section-toggle").unwrap();
    app.wait_until(ROW, |rows| rows.len() == 3);
    let pinned = row(&mut app, "Hale Family");
    app.click_on(&pinned, Button::Right).unwrap();
    let unpin = item(&mut app, "Unpin");
    app.click_on(&unpin, Button::Left).unwrap();
    app.wait_until(".sd-conversation-row.data-pinned", <[Node]>::is_empty);
    app.click(".section-toggle").unwrap();
    app.wait_until(ROW, <[Node]>::is_empty);
    app.click(".space-button").unwrap();
    app.wait_until(ITEM, |items| !items.is_empty());
    key(&app, Key::ESCAPE);
    app.wait_until(ITEM, <[Node]>::is_empty);
    key(&app, Key::TAB);
    app.wait_until(".section-toggle", |all| all.iter().any(|t| t.focused));
    key(&app, Key::ENTER);
    app.wait_until(ROW, |rows| rows.len() == 3);
}

fn delete_space(app: &mut App<'_>, tile: &Node) {
    app.click_on(tile, Button::Right).unwrap();
    let delete = item(app, "Delete space");
    app.click_on(&delete, Button::Left).unwrap();
    app.wait_until(".modal-header .title", |titles| !titles.is_empty());
}

fn confirm(app: &mut App<'_>) {
    app.click(".modal-footer .button.danger").unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
}

#[test]
fn the_open_chat_of_a_deleted_space_is_open_in_home() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let family = space(&mut app, 2);
    open(&mut app, "Cousins Corner");
    delete_space(&mut app, &family);
    app.wait_until(".modal .description", |says| {
        texts(says)[0].starts_with("Its 3 conversations move back to Home")
    });
    confirm(&mut app);
    app.wait_until(".space-name", <[Node]>::is_empty);
    app.wait_until(OPEN_ROW, |open| texts(open) == ["Cousins Corner"]);
    focus_is_somewhere(&mut app);
}

#[test]
fn a_space_deleted_in_the_drawer_leaves_that_open() {
    let display = Display::start(560, 700).unwrap();
    let mut app = demo(&display);
    app.wait_until(DRAWER, |rail| rail.iter().any(|rail| rail.x >= 0.0));
    let family = app.find(SPACES).unwrap().swap_remove(2);
    delete_space(&mut app, &family);
    confirm(&mut app);
    app.wait_until(SPACES, |tiles| tiles.len() == 2);
    app.wait_for(DRAWER);
    app.wait_until(".sheet-layer .", |all| all.iter().any(|node| node.focused));
}

#[test]
fn a_space_counts_only_the_chats_it_has() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    stand_on(&mut app, "Marlowe Quist");
    // A request can be filed as any chat, if its menu lets the user.
    app.display.key(Key::F10, Modifiers::SHIFT).unwrap();
    go_to(&mut app, "Move to space");
    key(&app, Key::RIGHT);
    go_to(&mut app, "🏡  Family");
    key(&app, Key::ENTER);
    app.wait_until(".menu-list", <[Node]>::is_empty);
    let family = space(&mut app, 2);
    app.wait_until(TITLES, |all| texts(all).contains(&"Marlowe Quist"));
    app.happens(&json!({"what": "answered", "chat": "request-dm", "answer": "delete"}));
    app.wait_until(ROW, |rows| rows.len() == 3);
    delete_space(&mut app, &family);
    app.wait_until(".modal .description", |says| {
        texts(says)[0].starts_with("Its 3 conversations")
    });
}

#[test]
fn a_folder_keeps_the_focus_on_its_tiles() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["folder"]);
    app.wait_until(".mini", |minis| minis.len() == 2);
    app.click(".rail-item.accent .tile").unwrap();
    let on_rail = |app: &mut App<'_>, selector: &str| {
        app.wait_until(selector, |all| all.iter().any(|node| node.focused));
    };
    // Home is the first tile, the folder the second.
    app.wait_until(".rail-item.accent .tile", |all| all[0].focused);
    key(&app, Key::DOWN);
    app.wait_until(SPACES, |all| all[0].focused);
    key(&app, Key::ENTER);
    app.wait_until(".folder-open .rail-item.hue", |tiles| tiles.len() == 2);
    on_rail(&mut app, ".folder-head .tile");
    // Its own menu closes it, and Enter opens it again.
    choose(&mut app, &["Collapse folder"]);
    app.wait_until(".folder-open", <[Node]>::is_empty);
    app.wait_until(SPACES, |all| all[0].focused);
    key(&app, Key::ENTER);
    on_rail(&mut app, ".folder-head .tile");
    key(&app, Key::DOWN);
    on_rail(&mut app, ".folder-open .rail-item.hue .tile");
    choose(&mut app, &["Remove from folder"]);
    app.wait_until(".folder-open .rail-item.hue", |tiles| tiles.len() < 2);
    on_rail(&mut app, SPACES);
}

#[test]
fn back_from_an_emptied_archive_the_focus_is_in_the_list() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    app.click(".archive-entry").unwrap();
    app.wait_until(ROW, |rows| rows.len() == 1);
    // The view stays while the window has no room for it.
    narrow(&mut app);
    app.wait_until(ROW, |rows| rows.len() <= 1);
    wide(&mut app);
    app.wait_until(ROW, |rows| rows.len() == 1);
    let archived = titles(&mut app).swap_remove(0);
    stand_on(&mut app, &archived);
    // There is no other to go to.
    app.display.key(Key::DOWN, Modifiers::ALT).unwrap();
    app.display.key(Key::UP, Modifiers::ALT).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    app.wait_until(OPEN_ROW, |open| texts(open) == [archived.as_str()]);

    app.click(".sd-sidebar .chat-row").unwrap();
    has_focus(&mut app, &archived);
    choose(&mut app, &["Unarchive"]);
    app.wait_until(ROW, <[Node]>::is_empty);
    focus_is_somewhere(&mut app);
    app.click(".archive-header .icon-button").unwrap();
    app.wait_until(ROW, |rows| rows.len() > 5);
    assert!(app.find(".archive-entry").unwrap().is_empty());
    app.wait_until(BUTTONS, |all| all.iter().any(|row| row.focused));
}

#[test]
fn the_row_with_the_focus_hands_it_to_the_composer_when_it_has_no_room() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    stand_on(&mut app, "Priya Castellan");
    narrow(&mut app);
    app.wait_until(ROW, <[Node]>::is_empty);
    app.wait_until(".composer-text", |all| all.iter().any(|f| f.focused));
    // The drawer that was open then does not come back.
    app.click(".sd-navigation-toggle").unwrap();
    app.wait_for(DRAWER);
    wide(&mut app);
    app.wait_until(ROW, |rows| !rows.is_empty());
    narrow(&mut app);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(app.find(DRAWER).unwrap().is_empty());
}

#[test]
fn a_space_that_is_put_into_a_folder_keeps_the_focus() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    app.click(".rail-item.accent .tile").unwrap();
    key(&app, Key::DOWN);
    app.wait_until(SPACES, |all| all[0].focused);
    choose(
        &mut app,
        &["Add to folder", "New folder with Climbing Club"],
    );
    // It is put after the one it joins.
    app.wait_until(".folder-open .rail-item.hue .tile", |tiles| {
        tiles.len() == 2 && tiles[1].focused
    });
}
