//! The rail and the sidebar on the demo account, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{OPEN_ROW, ROW, demo, demo_with, nth, open, picture, scroll_until, start, texts};
use snowdrop_journey::{App, Display, Key, Modifiers, Node};

#[test]
fn the_demo_lists_its_chats() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let titles = app.find(".sd-conversation-row .title").unwrap();
    assert!(titles.len() > 3, "{titles:?}");
    picture(&mut app, "sidebar.png");
}

/// Many desktops come with a style for every GTK app.
#[test]
fn the_desktops_own_theme_stays_out() {
    let height = |css: &str| {
        let display = Display::start(1200, 800).unwrap();
        let folder = display.folder().join("gtk-4.0");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("gtk.css"), css).unwrap();
        demo(&display).find(ROW).unwrap()[0].height
    };
    assert!((height("button { padding: 30px; } label { margin: 9px; }") - height("")).abs() < 0.1);
}

#[test]
fn alt_and_the_arrows_go_from_chat_to_chat() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let titles = app.find(".sd-conversation-row .title").unwrap();
    let titles = texts(&titles);
    for title in &titles[..2] {
        display.key(Key::DOWN, Modifiers::ALT).unwrap();
        app.wait_until(OPEN_ROW, |open| texts(open) == [*title]);
    }
    display.key(Key::UP, Modifiers::ALT).unwrap();
    app.wait_until(OPEN_ROW, |open| texts(open) == titles[..1]);
}

fn focused_title(app: &mut App<'_>) -> Option<String> {
    let rows = app.find(".chat-row").unwrap();
    let row = rows.iter().find(|row| row.focused)?;
    let titles = app.find(".chat-row .title").unwrap();
    let title = titles
        .into_iter()
        .find(|title| title.y >= row.y && title.y < row.y + row.height)?;
    title.text
}

#[test]
fn tab_enters_the_list_once_and_the_arrows_walk_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let titles = app.find(".chat-row .title").unwrap();
    app.click(".sd-conversation-row.data-pinned").unwrap();
    app.wait_until(".chat-row", nth(0, |one| one.focused));
    for (key, at) in [
        (Key::DOWN, 1),
        (Key::DOWN, 2),
        (Key::UP, 1),
        (Key::END, titles.len()),
        (Key::DOWN, titles.len()),
        (Key::UP, titles.len() - 1),
    ] {
        display.key(key, Modifiers::NONE).unwrap();
        if at == titles.len() {
            app.wait_until(".archive-entry", nth(0, |one| one.focused));
        } else {
            app.wait_until(".chat-row", nth(at, |one| one.focused));
            assert_eq!(focused_title(&mut app), titles[at].text);
        }
    }
    // The arrows moved the focus only, and Tab leaves for what comes after the list.
    app.wait_until(OPEN_ROW, nth(0, |one| one.text == titles[0].text));
    display.key(Key::TAB, Modifiers::NONE).unwrap();
    app.wait_until(".notifications", nth(0, |one| one.focused));
    display.key(Key::TAB, Modifiers::SHIFT).unwrap();
    // Back in it is the open chat that Tab goes to.
    app.wait_until(".chat-row", nth(0, |one| one.focused));
}

#[test]
fn a_space_shows_its_own_chats() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let width = app.wait_for(".sidebar-column").width;
    let tiles = app.find(".rail-item.hue .tile").unwrap();
    assert!(tiles.len() > 1);
    app.click(".rail-item.accent .tile").unwrap();
    // To the first space and back.
    display.key(Key::DOWN, Modifiers::NONE).unwrap();
    app.wait_until(".rail-item.hue .tile", nth(0, |one| one.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".rail-item.hue.data-selected", |tiles| tiles.len() == 1);
    app.wait_until(ROW, |rows| {
        !rows.is_empty()
            && rows
                .iter()
                .all(|row| row.classes.contains(&"data-variant-channel".into()))
    });
    app.wait_for(".space-name");
    assert!((app.wait_for(".sidebar-column").width - width).abs() < 0.1);
    assert_eq!(app.find(".find").unwrap(), []);
    picture(&mut app, "space.png");
    app.click(".rail-item.accent .tile").unwrap();
    app.wait_for(".find");
}

#[test]
fn a_closed_section_keeps_what_needs_the_user() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let all = app.find(ROW).unwrap().len();
    app.click(".section-toggle").unwrap();
    let left = app.wait_until(ROW, |rows| rows.len() < all);
    let stays = |row: &Node| {
        let has = |class: &str| row.classes.iter().any(|c| c == class);
        has("data-unread") || has("data-pinned")
    };
    assert!(left.iter().all(stays), "{left:?}");
    app.click(".section-toggle").unwrap();
    app.wait_until(ROW, |rows| rows.len() == all);
}

#[test]
fn the_archive_opens_in_place_and_takes_the_keyboard_along() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let all = app.find(ROW).unwrap().len();
    app.click(".archive-entry").unwrap();
    app.wait_until(ROW, |rows| rows.len() == 1);
    app.wait_until(".archive-header .icon-button", nth(0, |one| one.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(ROW, |rows| rows.len() == all);
    app.wait_until(".archive-entry", nth(0, |one| one.focused));
}

#[test]
fn a_folder_opens_and_closes_under_the_focus() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["folder"]);
    let mini = app.wait_until(".mini", |minis| minis.len() == 2);
    assert!((mini[0].width - mini[1].width).abs() < 0.1);
    picture(&mut app, "folder-closed.png");
    let folder = mini[0].clone();
    #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
    display
        .click(
            folder.x as i32,
            folder.y as i32,
            snowdrop_journey::Button::Left,
        )
        .unwrap();
    app.wait_until(".folder-open .rail-item.hue", |tiles| tiles.len() == 2);
    picture(&mut app, "folder-open.png");
    // The tile is another one now, and still has the keyboard.
    app.wait_until(".folder-head .tile", nth(0, |one| one.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".mini", |minis| minis.len() == 2);
}

#[test]
fn the_window_zooms_and_says_whether_it_notifies() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let height = app.find(ROW).unwrap()[0].height;
    display.key('=', Modifiers::CTRL).unwrap();
    app.wait_until(ROW, nth(0, |one| one.height > height));
    display.key('0', Modifiers::CTRL).unwrap();
    app.wait_until(ROW, nth(0, |one| (one.height - height).abs() < 0.1));
    app.click(".notifications").unwrap();
    app.wait_for(".notifications.notifications-off");
}

#[test]
fn placeholders_stand_in_until_the_chats_are_there() {
    const COMING: &str = ".sd-list-skeleton .face";
    let display = Display::start(1200, 800).unwrap();
    let mut app = start(&display, &["slow"]);
    app.wait_until(COMING, |faces| faces.len() == 7);
    assert!(app.find(ROW).unwrap().is_empty());
    picture(&mut app, "sidebar-coming.png");
    app.wait_until(ROW, |rows| !rows.is_empty());
    assert!(app.find(COMING).unwrap().is_empty());
}

/// Where the titles of the chats are.
fn places(titles: &[Node]) -> Vec<(String, f64)> {
    let place = |title: &Node| Some((title.text.clone()?, title.y));
    titles.iter().filter_map(place).collect()
}

#[test]
fn a_scrolled_list_stays_where_it_is_when_a_chat_goes_to_the_top() {
    const TITLE: &str = ".sd-conversation-row .title";
    let display = Display::start(1200, 460).unwrap();
    let mut app = demo(&display);
    let rows = app.find(ROW).unwrap();
    let first = rows[0].clone();
    app.hover_on(&rows[3]).unwrap();
    // A row is above what is shown, and there is more below.
    scroll_until(
        &mut app,
        1,
        ROW,
        nth(0, |one| one.y < first.y - first.height),
    );
    open(&mut app, "Ines Okafor");
    app.click(".composer-text").unwrap();
    app.wait_until(".composer-text", nth(0, |one| one.focused));
    let before = places(&app.find(TITLE).unwrap());
    display.type_text("hello").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    let of = |all: &[(String, f64)], title: &str| {
        let found = all.iter().find(|(is, _)| is == title);
        found.unwrap().1
    };
    app.wait_until(TITLE, |all| {
        let now = places(all);
        let stays = |title| (of(&now, title) - of(&before, title)).abs() < 1.0;
        // The first is pinned.
        now[1].0 == "Ines Okafor"
            && ["Thursday Wheel Club", "Allotment Plot 14", "Book Nook"]
                .into_iter()
                .all(stays)
    });
    picture(&mut app, "sidebar-anchored.png");
}

#[test]
fn ctrl_and_the_wheel_zoom_and_the_level_shows_for_a_moment() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let rows = app.find(ROW).unwrap();
    app.hover_on(&rows[2]).unwrap();
    display.hold(Modifiers::CTRL).unwrap();
    display.scroll(-1).unwrap();
    app.wait_until(".zoom-level", |level| texts(level) == ["110%"]);
    picture(&mut app, "zoom-level.png");
    app.wait_until(ROW, nth(0, |one| one.height > rows[0].height));
    display.scroll(1).unwrap();
    app.wait_until(".zoom-level", |level| texts(level) == ["100%"]);
    display.hold(Modifiers::NONE).unwrap();
    app.wait_until(".zoom-level", <[Node]>::is_empty);
    // Nothing scrolled meanwhile.
    let now = app.find(ROW).unwrap();
    assert!((now[0].y - rows[0].y).abs() < 0.1);
}

#[test]
fn the_arrows_go_on_from_a_click_and_from_the_ends() {
    const WALKED: &str = ".sd-sidebar .data-roving-item";
    let display = Display::start(1200, 1000).unwrap();
    let mut app = demo(&display);
    let is_on = |app: &mut App<'_>, at: usize| {
        app.wait_until(WALKED, |all| {
            all.iter().position(|one| one.focused) == Some(at)
        });
    };
    let press = |key: Key| display.key(key, Modifiers::NONE).unwrap();
    open(&mut app, "Priya Castellan");
    // Opening a chat goes to its messages: back to the row.
    let row = common::row(&mut app, "Priya Castellan");
    app.click_on(&row, snowdrop_journey::Button::Left).unwrap();
    let all = app.wait_until(WALKED, |all| all.iter().any(|one| one.focused));
    let at = all.iter().position(|one| one.focused).unwrap();
    press(Key::UP);
    is_on(&mut app, at - 1);
    press(Key::HOME);
    is_on(&mut app, 0);
    press(Key::DOWN);
    is_on(&mut app, 1);
    press(Key::END);
    is_on(&mut app, all.len() - 1);
    press(Key::UP);
    is_on(&mut app, all.len() - 2);
}
