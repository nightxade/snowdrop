//! Vim mode in the demo, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{OPEN_ROW, demo_with, open, picture, row, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TEXT: &str = ".composer-text";
const MODE: &str = ".vim-label";
const KEYS: &str = ".vim-keys";
const BLOCK: &str = ".vim-block";
const CURRENT: &str = ".message-row.data-current";
const WORDS: &str = ".sd-message-body .words";

fn press(app: &App<'_>, key: Key) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

fn is_in(app: &mut App<'_>, mode: &str) {
    app.wait_until(MODE, |modes| texts(modes) == [mode]);
}

fn says(app: &mut App<'_>, wanted: &str) {
    app.wait_until(TEXT, |fields| {
        fields.len() == 1 && fields[0].text.as_deref() == Some(wanted)
    });
}

/// The keyboard is on a message.
fn on_messages(app: &mut App<'_>) -> Node {
    let all = app.wait_until(CURRENT, |rows| rows.iter().any(|row| row.focused));
    all.into_iter().find(|row| row.focused).unwrap()
}

fn writes(app: &mut App<'_>) {
    app.wait_until(TEXT, |fields| fields.iter().any(|field| field.focused));
}

fn is_open(app: &mut App<'_>, title: &str) {
    app.wait_until(OPEN_ROW, |rows| texts(rows) == [title]);
}

#[test]
fn a_chat_is_read_and_answered_by_vims_keys() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    open(&mut app, "Lucía Fenwick");
    // The click was on the row, but the keyboard goes on in the chat.
    let newest = on_messages(&mut app);
    display.type_text("2k").unwrap();
    app.wait_until(CURRENT, |rows| {
        rows.iter().any(|row| row.focused && row.y < newest.y)
    });
    display.type_text("G").unwrap();
    app.wait_until(CURRENT, |rows| {
        rows.iter()
            .any(|row| row.focused && (row.y - newest.y).abs() < 1.0)
    });
    // A letter that is no command is not written either: what comes after it shows that.
    display.type_text("xi").unwrap();
    writes(&mut app);
    is_in(&mut app, "INSERT");
    says(&mut app, "");
    assert!(app.find(BLOCK).unwrap().is_empty());
    display.type_text("see you there").unwrap();
    says(&mut app, "see you there");
    press(&app, Key::ESCAPE);
    is_in(&mut app, "NORMAL");
    app.wait_until(BLOCK, |blocks| texts(blocks) == ["e"]);
    picture(&mut app, "vim-normal.png");
    display.type_text("d").unwrap();
    app.wait_until(KEYS, |keys| texts(keys) == ["d"]);
    display.type_text("b").unwrap();
    says(&mut app, "see you e");
    display.type_text("u").unwrap();
    says(&mut app, "see you there");
    display.type_text("v0").unwrap();
    is_in(&mut app, "VISUAL");
    app.wait_until(BLOCK, |blocks| texts(blocks) == ["s"]);
    picture(&mut app, "vim-visual.png");
    press(&app, Key::ESCAPE);
    is_in(&mut app, "NORMAL");
    press(&app, Key::ENTER);
    app.wait_until(WORDS, |all| texts(all).last() == Some(&"see you there"));
    // Empty, it still shows where one is.
    says(&mut app, "");
    app.wait_until(BLOCK, |blocks| blocks.len() == 1 && blocks[0].width > 3.0);
    picture(&mut app, "vim-empty.png");
    press(&app, Key::ESCAPE);
    on_messages(&mut app);
    picture(&mut app, "vim-messages.png");
}

#[test]
fn vims_keys_go_from_chat_to_chat() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    open(&mut app, "Lucía Fenwick");
    on_messages(&mut app);
    display.type_text("2J").unwrap();
    is_open(&mut app, "Rafferty Obi");
    on_messages(&mut app);
    display.type_text("K").unwrap();
    is_open(&mut app, "Annika Moreau");
    on_messages(&mut app);
    // From a composer in Normal mode it is not about its text.
    display.type_text("i").unwrap();
    writes(&mut app);
    display.type_text("hm").unwrap();
    says(&mut app, "hm");
    press(&app, Key::ESCAPE);
    is_in(&mut app, "NORMAL");
    display.type_text("/").unwrap();
    app.wait_until(".chat-search", |panels| panels.len() == 1);
    says(&mut app, "hm");
    press(&app, Key::ESCAPE);
    app.wait_until(".chat-search", <[Node]>::is_empty);
    on_messages(&mut app);
    // The mode of a chat is kept for it.
    let other = row(&mut app, "Priya Castellan");
    app.click_on(&other, Button::Left).unwrap();
    is_open(&mut app, "Priya Castellan");
    is_in(&mut app, "INSERT");
    let back = row(&mut app, "Annika Moreau");
    app.click_on(&back, Button::Left).unwrap();
    is_open(&mut app, "Annika Moreau");
    is_in(&mut app, "NORMAL");
    on_messages(&mut app);
}

#[test]
fn a_click_puts_the_block_where_it_was() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    open(&mut app, "Priya Castellan");
    on_messages(&mut app);
    display.type_text("iabcdef").unwrap();
    says(&mut app, "abcdef");
    press(&app, Key::ESCAPE);
    app.wait_until(BLOCK, |blocks| texts(blocks) == ["f"]);
    let block = app.wait_for(BLOCK);
    let field = app.wait_for(TEXT);
    let first = Node {
        width: 6.0,
        ..field
    };
    app.click_on(&first, Button::Left).unwrap();
    let blocks = app.wait_until(BLOCK, |blocks| texts(blocks) == ["a"]);
    assert!(blocks[0].x < block.x);
    assert!((blocks[0].y - block.y).abs() < 1.0);
    // Suggestions are for what is typed.
    display.type_text("A @").unwrap();
    app.wait_until(".suggestion", |all| !all.is_empty());
    press(&app, Key::ESCAPE);
    app.wait_until(".suggestion", <[Node]>::is_empty);
    is_in(&mut app, "INSERT");
    press(&app, Key::ESCAPE);
    is_in(&mut app, "NORMAL");
}

#[test]
fn another_space_is_opened_on_its_messages() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    open(&mut app, "Lucía Fenwick");
    on_messages(&mut app);
    // No chat was open there yet.
    display.type_text("gt").unwrap();
    app.wait_until(OPEN_ROW, <[Node]>::is_empty);
    let chat = row(&mut app, "Orchard · Release Train");
    app.click_on(&chat, Button::Left).unwrap();
    is_open(&mut app, "Orchard · Release Train");
    on_messages(&mut app);
    display.type_text("gT").unwrap();
    is_open(&mut app, "Lucía Fenwick");
    on_messages(&mut app);
    display.type_text("gt").unwrap();
    is_open(&mut app, "Orchard · Release Train");
    on_messages(&mut app);
}
