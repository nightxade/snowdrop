//! The demo on a display of its own.
#![allow(
    dead_code,
    clippy::unwrap_used,
    reason = "each test uses its part, and ends where a step fails"
)]

use std::path::Path;
use std::process::Command;

use snowdrop_journey::{App, Display, Node};

pub const ROW: &str = ".sd-conversation-row";
pub const OPEN_ROW: &str = ".sd-conversation-row.data-selected .title";

pub fn demo(display: &Display) -> App<'_> {
    demo_with(display, &[])
}

pub fn demo_with<'a>(display: &'a Display, arguments: &[&str]) -> App<'a> {
    // Cargo builds the examples beside the tests.
    let mut program = std::env::current_exe().expect("this test is a file");
    program.pop();
    program.pop();
    let mut command = Command::new(program.join("examples/demo"));
    command.args(arguments);
    let mut app = App::start(display, command).unwrap();
    app.wait_for(".demo-ready");
    app.wait_until(ROW, |rows| !rows.is_empty());
    app
}

pub fn texts(nodes: &[Node]) -> Vec<&str> {
    nodes
        .iter()
        .filter_map(|node| node.text.as_deref())
        .collect()
}

/// The row of a chat.
pub fn row(app: &mut App<'_>, title: &str) -> Node {
    let titles = app.find(".sd-conversation-row .title").unwrap();
    let at = titles.iter().position(|t| t.text.as_deref() == Some(title));
    app.find(ROW).unwrap().swap_remove(at.unwrap())
}

/// Keeps a picture, for whoever asked for them.
pub fn picture(app: &mut App<'_>, name: &str) {
    if let Some(folder) = std::env::var_os("SNOWDROP_SCREENSHOTS") {
        app.screenshot(&Path::new(&folder).join(name)).unwrap();
    }
}
