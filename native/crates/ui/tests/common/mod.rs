//! The demo on a display of its own.
#![allow(
    dead_code,
    clippy::unwrap_used,
    reason = "each test uses its part, and ends where a step fails"
)]

use std::path::Path;
use std::process::Command;

use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

pub const ROW: &str = ".sd-conversation-row";
pub const ITEM: &str = ".menu-item";
pub const OPEN_ROW: &str = ".sd-conversation-row.data-selected .title";

pub fn demo(display: &Display) -> App<'_> {
    demo_with(display, &[])
}

pub fn demo_with<'a>(display: &'a Display, arguments: &[&str]) -> App<'a> {
    let mut app = start(display, arguments);
    app.wait_for(".demo-ready");
    app.wait_until(ROW, |rows| !rows.is_empty());
    app
}

/// The demo from its first moment, before it has anything to show.
pub fn start<'a>(display: &'a Display, arguments: &[&str]) -> App<'a> {
    // Cargo builds the examples beside the tests.
    let mut program = std::env::current_exe().expect("this test is a file");
    program.pop();
    program.pop();
    let mut command = Command::new(program.join("examples/demo"));
    command.args(arguments);
    App::start(display, command).unwrap()
}

pub fn texts(nodes: &[Node]) -> Vec<&str> {
    nodes
        .iter()
        .filter_map(|node| node.text.as_deref())
        .collect()
}

/// Takes the widgets once the one at `at` is there and is like that. Until then a wait goes on.
pub fn nth(at: usize, is: impl Fn(&Node) -> bool) -> impl Fn(&[Node]) -> bool {
    move |nodes| nodes.get(at).is_some_and(&is)
}

/// The row of a chat.
pub fn row(app: &mut App<'_>, title: &str) -> Node {
    let titles = app.find(".sd-conversation-row .title").unwrap();
    let at = titles.iter().position(|t| t.text.as_deref() == Some(title));
    app.find(ROW).unwrap().swap_remove(at.unwrap())
}

/// The entry of the open menu with this label.
pub fn item(app: &mut App<'_>, label: &str) -> Node {
    let labels = app.wait_until(".menu-item .text", |texts| {
        texts.iter().any(|text| text.text.as_deref() == Some(label))
    });
    let at = labels
        .iter()
        .position(|text| text.text.as_deref() == Some(label));
    app.find(ITEM).unwrap().swap_remove(at.unwrap())
}

/// Keeps a picture, for whoever asked for them.
pub fn picture(app: &mut App<'_>, name: &str) {
    if let Some(folder) = std::env::var_os("SNOWDROP_SCREENSHOTS") {
        // What comes in has come in.
        std::thread::sleep(std::time::Duration::from_millis(400));
        app.screenshot(&Path::new(&folder).join(name)).unwrap();
    }
}

/// Goes to the first space, and gives the rows of its chats.
pub fn first_space(app: &mut App<'_>) -> Vec<Node> {
    let tiles = app.wait_until(".rail-item.hue .tile", |tiles| !tiles.is_empty());
    app.click_on(&tiles[0], Button::Left).unwrap();
    // Until then the rows are those from before.
    app.wait_for(".space-name");
    app.wait_until(ROW, |rows| rows.len() > 1)
}

/// Opens a chat from the list.
pub fn open(app: &mut App<'_>, title: &str) {
    let row = row(app, title);
    app.click_on(&row, Button::Left).unwrap();
    app.wait_until(OPEN_ROW, |open| texts(open) == [title]);
    // The row says so before the messages are there, and a wheel turned until then is lost.
    app.wait_until(".message-row", |rows| !rows.is_empty());
}

/// Hides the members of the open group, so that its messages have the whole width.
pub fn without_members(app: &mut App<'_>) {
    app.click(".sd-member-toggle").unwrap();
    app.wait_until(".members", <[Node]>::is_empty);
}

/// Goes from the message with the focus into it, to its first button.
pub fn enter_message(app: &mut App<'_>) {
    app.display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".message-row .", |all| all.iter().any(|part| part.focused));
}

/// Turns the wheel, by `lines` a time, until `there` takes the widgets that match.
#[track_caller]
pub fn scroll_until(
    app: &mut App<'_>,
    lines: i32,
    selector: &str,
    there: impl Fn(&[Node]) -> bool,
) {
    for _ in 0..60 {
        if there(&app.find(selector).unwrap()) {
            return;
        }
        app.display.scroll(lines).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    panic!("scrolling does not come to {selector}");
}

/// Presses Tab until `there` takes the widgets that match. The focus is to be at rest
/// before, and each press waits for the last one to arrive: under load it would go past what it
/// looks for.
#[track_caller]
pub fn tab_to(app: &mut App<'_>, selector: &str, there: impl Fn(&[Node]) -> bool) {
    let focus = |all: &[Node]| all.iter().find(|node| node.focused).cloned();
    for _ in 0..30 {
        if there(&app.find(selector).unwrap()) {
            return;
        }
        let before = focus(&app.find(".").unwrap());
        app.display.key(Key::TAB, Modifiers::NONE).unwrap();
        app.wait_until(".", |all| focus(all) != before);
    }
    panic!("Tab does not come to {selector}");
}
