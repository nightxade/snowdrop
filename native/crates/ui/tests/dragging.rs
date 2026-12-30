//! Chats dragged to spaces and categories, and tiles dragged along the rail.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{OPEN_ROW, ROW, demo, demo_with, first_space, nth, picture, row, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const SPACES: &str = ".rail-item.space .tile";
const TITLE: &str = ".sd-conversation-row .title";
const DRAGGED: &str = ".sd-conversation-row.data-dragging";

#[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
fn middle(node: &Node) -> (i32, i32) {
    let (x, y) = (node.x + node.width / 2.0, node.y + node.height / 2.0);
    (x as i32, y as i32)
}

/// Takes something along to a place, without letting go. The first steps are small ones, as a
/// hand's are.
fn drag(display: &Display, from: (i32, i32), to: (i32, i32)) {
    display.move_pointer(from.0, from.1).unwrap();
    display.press(Button::Left).unwrap();
    for step in [4, 8] {
        display.move_pointer(from.0, from.1 + step).unwrap();
    }
    display.move_pointer(to.0, to.1).unwrap();
}

/// What the tiles of the spaces say, from the top.
fn faces(app: &mut App<'_>) -> Vec<String> {
    let faces = app.find(".rail-item.space .tile .initials").unwrap();
    let emoji = app.find(".rail-item.space .tile .emoji").unwrap();
    let mut all: Vec<_> = faces.into_iter().chain(emoji).collect();
    all.sort_by(|a, b| a.y.total_cmp(&b.y));
    all.into_iter().filter_map(|face| face.text).collect()
}

#[test]
fn a_group_goes_to_the_space_it_is_dropped_on() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let group = middle(&row(&mut app, "Book Nook"));
    let space = middle(&app.find(SPACES).unwrap()[0]);
    drag(&display, group, space);
    app.wait_for(".tile.data-drop");
    app.wait_for(DRAGGED);
    picture(&mut app, "drag-chat.png");
    display.release(Button::Left).unwrap();
    app.wait_until(TITLE, |rows| !texts(rows).contains(&"Book Nook"));
    app.wait_until(".toast .title", |toasts| texts(toasts) == ["Moved to Work"]);
    assert!(app.find(".tile.data-drop").unwrap().is_empty());
    // It was no click.
    assert!(app.find(OPEN_ROW).unwrap().is_empty());
    let rows = first_space(&mut app);
    assert!(!rows.is_empty());
    app.wait_until(TITLE, |rows| texts(rows).contains(&"Book Nook"));
}

#[test]
fn escape_gives_up_and_a_person_stays_in_home() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let before = app.find(TITLE).unwrap();
    let space = middle(&app.find(SPACES).unwrap()[0]);
    let group = middle(&row(&mut app, "Book Nook"));
    drag(&display, group, space);
    app.wait_for(".tile.data-drop");
    display.key(Key::ESCAPE, Modifiers::NONE).unwrap();
    app.wait_until(".tile.data-drop", <[Node]>::is_empty);
    app.wait_until(DRAGGED, <[Node]>::is_empty);
    display.release(Button::Left).unwrap();

    let person = middle(&row(&mut app, "Priya Castellan"));
    drag(&display, person, space);
    display.release(Button::Left).unwrap();
    // The next click shows that both were seen through.
    common::open(&mut app, "Book Nook");
    assert_eq!(texts(&app.find(TITLE).unwrap()), texts(&before));
}

#[test]
fn a_line_shows_where_in_a_category_a_chat_lands() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let rows = first_space(&mut app);
    let titles = app.find(TITLE).unwrap();
    let before = texts(&titles);
    // Onto the upper half of the second row. The first is pinned, and stays the first.
    let (x, y) = middle(&rows[1]);
    drag(&display, middle(&rows[2]), (x, y - 4));
    let line = app.wait_for(".drop-line");
    assert!((line.y - rows[1].y).abs() < 3.0, "{} {}", line.y, rows[1].y);
    app.wait_for(".chat-section.data-drop-active");
    picture(&mut app, "drag-line.png");
    display.release(Button::Left).unwrap();
    app.wait_until(TITLE, |rows| {
        texts(rows)[..3] == [before[0], before[2], before[1]] && rows.len() == before.len()
    });
    app.wait_until(".drop-line", <[Node]>::is_empty);
}

#[test]
fn home_takes_a_chat_back() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let rows = first_space(&mut app);
    let title = app.find(TITLE).unwrap()[0].text.clone().unwrap();
    let home = middle(&app.find(".rail-item.accent .tile").unwrap()[0]);
    drag(&display, middle(&rows[0]), home);
    app.wait_for(".rail-item.accent .tile.data-drop");
    display.release(Button::Left).unwrap();
    app.wait_until(TITLE, |rows| !texts(rows).contains(&title.as_str()));
    display.click(home.0, home.1, Button::Left).unwrap();
    app.wait_until(TITLE, |rows| texts(rows).contains(&title.as_str()));
}

#[test]
fn a_tile_goes_between_others_or_into_one() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let before = faces(&mut app);
    let tiles = app.find(SPACES).unwrap();
    let (x, top) = middle(&tiles[0]);
    let step = middle(&tiles[1]).1 - top;
    // To the edge of the next: they change places at once.
    drag(&display, (x, top), (x + 30, top + step * 5 / 8));
    app.wait_until(
        ".rail-item.space",
        nth(1, |one| {
            one.classes.iter().any(|class| class == "data-dragging")
        }),
    );
    picture(&mut app, "drag-tile.png");
    // Onto its middle: it stays, and has a ring.
    display.move_pointer(x, top + step).unwrap();
    app.wait_for(".tile.data-drop");
    app.wait_until(
        ".rail-item.space",
        nth(0, |one| {
            one.classes.iter().any(|class| class == "data-dragging")
        }),
    );
    picture(&mut app, "drag-into.png");
    // Back, and let go between them.
    display.move_pointer(x, top + step * 5 / 8).unwrap();
    app.wait_until(".tile.data-drop", <[Node]>::is_empty);
    display.release(Button::Left).unwrap();
    app.wait_until(".rail-item.data-dragging", <[Node]>::is_empty);
    let now = faces(&mut app);
    assert_eq!(
        [&now[1], &now[0], &now[2]],
        [&before[0], &before[1], &before[2]]
    );

    drag(&display, (x, top), (x, top + step));
    app.wait_for(".tile.data-drop");
    display.release(Button::Left).unwrap();
    // The two are a folder now.
    app.wait_until(".folder-open .rail-item.space", |two| two.len() == 2);
}

#[test]
fn a_folder_goes_along_with_what_is_in_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["folder"]);
    let mini = app.wait_until(".mini", |minis| minis.len() == 2);
    let space = middle(&app.find(SPACES).unwrap()[0]);
    let from = middle(&mini[0]);
    drag(&display, from, (space.0, space.1));
    app.wait_for(".rail-item.data-dragging");
    // A folder goes into nothing.
    assert!(app.find(".tile.data-drop").unwrap().is_empty());
    display.release(Button::Left).unwrap();
    let was_below = from.1 > space.1;
    app.wait_until(
        ".mini",
        nth(0, |one| {
            let mini = middle(one).1;
            if was_below {
                mini < from.1 - 20
            } else {
                mini > from.1 + 20
            }
        }),
    );
}

#[test]
fn a_list_scrolls_while_something_is_held_at_its_end() {
    let display = Display::start(1200, 560).unwrap();
    let mut app = demo(&display);
    let list = app.find(".sd-conversation-list").unwrap()[0].clone();
    let group = row(&mut app, "Thursday Wheel Club");
    let (x, y) = middle(&group);
    #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
    let bottom = (list.y + list.height) as i32;
    drag(&display, (x, y), (x, bottom - 8));
    app.wait_until(ROW, nth(0, |one| one.y < list.y - one.height));
    #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
    let top = list.y as i32 + 8;
    display.move_pointer(x, top).unwrap();
    app.wait_until(ROW, nth(0, |one| one.y >= list.y));
    display.release(Button::Left).unwrap();
}

#[test]
fn what_is_dropped_where_it_is_already_stays_as_it_was() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    // A group of Home, on Home.
    let before = app.find(TITLE).unwrap();
    let home = middle(&app.find(".rail-item.accent .tile").unwrap()[0]);
    let group = middle(&row(&mut app, "Book Nook"));
    drag(&display, group, home);
    app.wait_for(DRAGGED);
    display.release(Button::Left).unwrap();
    app.wait_until(DRAGGED, <[Node]>::is_empty);
    common::a_while(&mut app);
    assert_eq!(app.find(".toast").unwrap(), []);
    assert_eq!(texts(&app.find(TITLE).unwrap()), texts(&before));
    // One in the second category of a space, on that space.
    let climbing = app.find(SPACES).unwrap().swap_remove(1);
    app.click_on(&climbing, Button::Left).unwrap();
    app.wait_for(".space-name");
    let before = app.wait_until(TITLE, |all| all.len() == 3);
    let trips = middle(&before[2]);
    drag(&display, trips, middle(&climbing));
    app.wait_for(DRAGGED);
    display.release(Button::Left).unwrap();
    app.wait_until(DRAGGED, <[Node]>::is_empty);
    common::a_while(&mut app);
    assert_eq!(app.find(".toast").unwrap(), []);
    let place =
        |all: &[Node]| -> Vec<_> { all.iter().map(|one| (one.text.clone(), one.y)).collect() };
    assert_eq!(place(&app.find(TITLE).unwrap()), place(&before));
}
