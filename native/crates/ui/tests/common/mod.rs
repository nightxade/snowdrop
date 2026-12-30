//! The demo on a display of its own.
#![allow(
    dead_code,
    clippy::unwrap_used,
    reason = "each test uses its part, and ends where a step fails"
)]

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde_json::json;

use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

pub const ROW: &str = ".sd-conversation-row";
pub const ITEM: &str = ".menu-item";
/// Where messages are written, and where one is edited.
pub const COMPOSER: &str = ".sd-composer .composer-text";
pub const EDITOR: &str = ".message-editor .composer-text";
/// What the messages say, and the one the keyboard is at.
pub const WORDS: &str = ".sd-message-body .words";
pub const CURRENT: &str = ".message-row.data-current";
pub const PENDING: &str = ".message-row.data-pending";
pub const PANE: &str = ".sd-message-pane";
/// Where what is in sight ends in a window as high as it wants to be.
const LOWEST: f64 = 790.0;
/// The name of the open chat.
pub const CHAT: &str = ".chat-title-text";
/// The title of the open dialog.
pub const TITLE: &str = ".modal-header .title";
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

/// What says `label` in one of these, once it does.
#[track_caller]
pub fn labelled(app: &mut App<'_>, selector: &str, label: &str) -> Node {
    let is_it = |node: &Node| node.text.as_deref() == Some(label);
    let all = app.wait_until(&format!("{selector} ."), |all| all.iter().any(is_it));
    all.into_iter().find(is_it).unwrap()
}

/// Keeps a picture, for whoever asked for them.
pub fn picture(app: &mut App<'_>, name: &str) {
    if let Some(folder) = std::env::var_os("SNOWDROP_SCREENSHOTS") {
        // What fades in has done so. Only a person looks at these.
        std::thread::sleep(Duration::from_millis(400));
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

/// Opens a chat that messages are just coming to. It goes up in the list with them, away from under
/// the pointer.
pub fn open_unread(app: &mut App<'_>, title: &str) {
    app.wait_until(".sd-conversation-row.data-unread .title", |all| {
        texts(all).contains(&title)
    });
    open(app, title);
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

/// Has so many messages arrive in a chat of a direct contact: "filler 1" and so on.
pub fn fill(app: &mut App<'_>, chat: &str, count: u32) {
    app.happens(&json!({"what": "message", "chat": chat, "text": "filler", "count": count}));
}

/// Whether none of it is below the end of a window as high as it wants to be.
pub fn is_in_sight(node: &Node) -> bool {
    node.y + node.height < LOWEST
}

/// Whether `selector` shows nothing but `text`, or shows it last.
pub fn ends_with(text: &str) -> impl Fn(&[Node]) -> bool {
    move |nodes| texts(nodes).last() == Some(&text)
}

/// The newest message says `text`, and all of it is seen, for as long as anything could still move
/// it. Gives how far it is from what is below.
#[track_caller]
pub fn newest_is_seen(app: &mut App<'_>, text: &str) -> f64 {
    let gap = |app: &mut App<'_>| {
        let last = app.find(WORDS).unwrap().pop()?;
        let is_it = last.text.as_deref() == Some(text);
        let field = app.find(COMPOSER).unwrap().pop()?;
        let pane = app.find(".sd-message-pane").unwrap().pop()?;
        let end = (pane.y + pane.height).min(field.y);
        let gap = end - (last.y + last.height);
        (is_it && last.y >= pane.y && gap > 0.0).then_some(gap)
    };
    if app.until(gap).is_none() {
        picture(app, "not-in-view.png");
        let last = app.find(WORDS).unwrap().pop();
        panic!("{text:?} is not in view at the end: {last:?}");
    }
    a_while(app);
    gap(app).expect("nothing moves it away")
}

/// Makes everything larger or smaller by a step, and waits until it is. What the window says about
/// it goes away again; how high a button at its top is stays.
#[track_caller]
pub fn zoom(app: &mut App<'_>, key: char) {
    const BUTTON: &str = ".sd-demo-banner .button";
    let before = app.wait_for(BUTTON).height;
    app.display.key(key, Modifiers::CTRL).unwrap();
    app.wait_until(BUTTON, |now| {
        now.len() == 1 && (now[0].height - before).abs() > 0.5
    });
}

/// Leaves the window no room for what is beside the chat: everything in it is larger. The display
/// can't make a window wide again, but this can be undone with [`wide`].
pub fn narrow(app: &mut App<'_>) {
    // To 110%, 125%, 150%, 175% and 200%.
    for _ in 0..5 {
        zoom(app, '+');
    }
    app.wait_for(".sd-navigation-toggle");
}

pub fn wide(app: &mut App<'_>) {
    app.display.key('0', Modifiers::CTRL).unwrap();
    app.wait_until(".sd-navigation-toggle", <[Node]>::is_empty);
}

/// The keyboard still has somewhere to go on from.
#[track_caller]
pub fn focus_is_somewhere(app: &mut App<'_>) {
    app.wait_until(".", |all| all.iter().any(|node| node.focused));
}

pub fn focused(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| node.focused)
}

#[track_caller]
pub fn has_focus(app: &mut App<'_>, selector: &str) {
    app.wait_until(selector, focused);
}

/// It has the focus, and nothing takes it away again.
#[track_caller]
pub fn keeps_focus(app: &mut App<'_>, selector: &str) {
    has_focus(app, selector);
    a_while(app);
    assert!(focused(&app.find(selector).unwrap()), "{selector} lost it");
}

/// A little longer than a click beside something new is taken for the end of a double-click.
pub const NOT_STRAY: Duration = Duration::from_millis(450);

/// For what must not happen. What should happen is waited for, and what was just done is over when
/// the app answers: there is no need to give it time.
#[track_caller]
pub fn a_while(app: &mut App<'_>) {
    app.pass(Duration::from_millis(600));
}

/// Clicks what says `label` in one of these, once it can be used.
#[track_caller]
pub fn press(app: &mut App<'_>, selector: &str, label: &str) {
    let is_it = |node: &Node| node.text.as_deref() == Some(label) && node.enabled;
    let all = app.wait_until(&format!("{selector} ."), |all| all.iter().any(is_it));
    let it = all.into_iter().find(is_it).unwrap();
    app.click_on(&it, Button::Left).unwrap();
}

pub fn key(app: &App<'_>, key: impl Into<Key>) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

pub fn with_ctrl(app: &App<'_>, key: impl Into<Key>) {
    app.display.key(key, Modifiers::CTRL).unwrap();
}

/// The open dialog is this one.
#[track_caller]
pub fn titled(app: &mut App<'_>, title: &str) {
    app.wait_until(TITLE, |titles| texts(titles) == [title]);
}

/// No dialog is open.
#[track_caller]
pub fn closed(app: &mut App<'_>) {
    app.wait_until(".modal", <[Node]>::is_empty);
}
