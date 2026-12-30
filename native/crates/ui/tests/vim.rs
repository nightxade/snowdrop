//! Vim mode in the demo, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::time::Duration;

use common::{
    CURRENT, OPEN_ROW, WORDS, demo_with, ends_with, fill, first_space, key, open, picture, row,
    texts,
};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TEXT: &str = ".composer-text";
const MODE: &str = ".vim-label";
const KEYS: &str = ".vim-keys";
const BLOCK: &str = ".vim-block";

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
    key(&app, Key::ESCAPE);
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
    key(&app, Key::ESCAPE);
    is_in(&mut app, "NORMAL");
    key(&app, Key::ENTER);
    app.wait_until(WORDS, |all| texts(all).last() == Some(&"see you there"));
    // Empty, it still shows where one is.
    says(&mut app, "");
    app.wait_until(BLOCK, |blocks| blocks.len() == 1 && blocks[0].width > 3.0);
    picture(&mut app, "vim-empty.png");
    key(&app, Key::ESCAPE);
    on_messages(&mut app);
    picture(&mut app, "vim-messages.png");
}

/// Time stands still, so nothing of the chat is there yet when the keys come.
#[test]
fn a_chat_that_is_slow_to_open_has_the_keyboard_before_its_messages() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim", "slow", "writes-at-once"]);
    let chat = row(&mut app, "Lucía Fenwick");
    app.click_on(&chat, Button::Left).unwrap();
    is_open(&mut app, "Lucía Fenwick");
    assert!(app.find(WORDS).unwrap().is_empty());
    display.type_text("jx").unwrap();
    says(&mut app, "");
    app.wait_until(WORDS, |all| !all.is_empty());
    says(&mut app, "");
    display.type_text("k").unwrap();
    on_messages(&mut app);
}

/// Vim mode as it is when it is switched on.
#[test]
fn the_composer_is_written_in_as_without_vim() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim", "vim-keys-only"]);
    open(&mut app, "Lucía Fenwick");
    let newest = on_messages(&mut app);
    display.type_text("i").unwrap();
    writes(&mut app);
    display.type_text("jk dw").unwrap();
    says(&mut app, "jk dw");
    assert!(app.find(MODE).unwrap().is_empty());
    assert!(app.find(BLOCK).unwrap().is_empty());
    key(&app, Key::ESCAPE);
    on_messages(&mut app);
    display.type_text("k").unwrap();
    app.wait_until(CURRENT, |rows| {
        rows.iter().any(|row| row.focused && row.y < newest.y)
    });
    display.type_text("A").unwrap();
    writes(&mut app);
    display.type_text("!").unwrap();
    says(&mut app, "jk dw!");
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
    key(&app, Key::ESCAPE);
    is_in(&mut app, "NORMAL");
    display.type_text("/").unwrap();
    app.wait_until(".chat-search", |panels| panels.len() == 1);
    says(&mut app, "hm");
    key(&app, Key::ESCAPE);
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
    key(&app, Key::ESCAPE);
    app.wait_until(BLOCK, |blocks| texts(blocks) == ["f"]);
    let block = app.wait_for(BLOCK);
    let field = app.wait_for(TEXT);
    let first = (field.x + 3.0, field.y + field.height / 2.0);
    app.click_at(first, Button::Left).unwrap();
    let blocks = app.wait_until(BLOCK, |blocks| texts(blocks) == ["a"]);
    assert!(blocks[0].x < block.x);
    assert!((blocks[0].y - block.y).abs() < 1.0);
    // Suggestions are for what is typed.
    display.type_text("A @").unwrap();
    app.wait_until(".suggestion", |all| !all.is_empty());
    key(&app, Key::ESCAPE);
    app.wait_until(".suggestion", <[Node]>::is_empty);
    is_in(&mut app, "INSERT");
    key(&app, Key::ESCAPE);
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

/// The keyboard is on the messages, and stays there.
#[track_caller]
fn stays_on_messages(app: &mut App<'_>) {
    common::keeps_focus(app, CURRENT);
}

fn send(app: &mut App<'_>, text: &str) {
    app.click(TEXT).unwrap();
    writes(app);
    app.display.type_text(text).unwrap();
    key(app, Key::ENTER);
    app.wait_until(WORDS, |all| texts(all).last() == Some(&text));
    app.wait_until(".message-row.data-pending", <[Node]>::is_empty);
}

#[test]
fn however_a_chat_is_opened_its_messages_have_the_keyboard() {
    let display = Display::start(1200, 800).unwrap();
    // Vim's keys come before the setting to write at once.
    let mut app = demo_with(&display, &["vim", "writes-at-once"]);
    open(&mut app, "Priya Castellan");
    app.click(TEXT).unwrap();
    writes(&mut app);
    open(&mut app, "Rafferty Obi");
    stays_on_messages(&mut app);
    app.happens(&json!({"what": "message", "chat": "dm-lucia", "text": "are you there"}));
    app.wait_until(".sd-conversation-row.data-unread .title", |all| {
        texts(all).contains(&"Lucía Fenwick")
    });
    display.type_text("]u").unwrap();
    app.wait_until(OPEN_ROW, |rows| {
        rows.len() == 1 && texts(rows) != ["Rafferty Obi"]
    });
    stays_on_messages(&mut app);
    display.key('k', Modifiers::CTRL).unwrap();
    app.wait_until(".palette-input", |field| {
        field.iter().any(|one| one.focused)
    });
    display.type_text("priy").unwrap();
    app.wait_until(".palette-item.data-selected .title", |all| {
        texts(all) == ["Priya Castellan"]
    });
    key(&app, Key::ENTER);
    is_open(&mut app, "Priya Castellan");
    stays_on_messages(&mut app);
}

#[test]
fn escape_leads_back_to_the_messages() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    // With no chat open the keyboard is let go.
    key(&app, Key::TAB);
    app.wait_until(".", |all| all.iter().any(|node| node.focused));
    key(&app, Key::ESCAPE);
    app.wait_until(".", |all| !all.iter().any(|node| node.focused));

    open(&mut app, "Priya Castellan");
    stays_on_messages(&mut app);
    for place in [
        ".sd-sidebar .chat-row",
        ".rail-item .tile",
        ".sd-chat-header .icon-button",
    ] {
        common::tab_to(&mut app, place, |all| all.iter().any(|node| node.focused));
        key(&app, Key::ESCAPE);
        on_messages(&mut app);
    }
    for typed in ["abc", ""] {
        display.type_text("/").unwrap();
        app.wait_until(".chat-search .input", |field| {
            field.iter().any(|one| one.focused)
        });
        display.type_text(typed).unwrap();
        key(&app, Key::ESCAPE);
        app.wait_until(".chat-search", <[Node]>::is_empty);
        on_messages(&mut app);
    }
    // And with its own button.
    display.type_text("/").unwrap();
    app.wait_for(".chat-search .input");
    let close = app.find(".chat-search-head .icon-button").unwrap().pop();
    app.click_on(&close.unwrap(), Button::Left).unwrap();
    app.wait_until(".chat-search", <[Node]>::is_empty);
    stays_on_messages(&mut app);
}

#[test]
fn the_block_is_hollow_while_the_keyboard_is_elsewhere() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    open(&mut app, "Priya Castellan");
    app.click(TEXT).unwrap();
    writes(&mut app);
    display.type_text("hello").unwrap();
    key(&app, Key::ESCAPE);
    is_in(&mut app, "NORMAL");
    let is_solid = |node: &Node| node.classes.iter().any(|class| class == "data-focused");
    app.wait_until(BLOCK, |blocks| blocks.iter().any(is_solid));
    let words = app.find(WORDS).unwrap().pop().unwrap();
    app.click_on(&words, Button::Left).unwrap();
    on_messages(&mut app);
    app.wait_until(BLOCK, |blocks| blocks.len() == 1 && !is_solid(&blocks[0]));
    picture(&mut app, "vim-hollow.png");
    // In another place than before, where it would be a double click for one who is this fast.
    let field = app.wait_for(TEXT);
    let end = field.x + field.width - 15.0;
    app.click_at((end, field.y + field.height / 2.0), Button::Left)
        .unwrap();
    writes(&mut app);
    app.wait_until(BLOCK, |blocks| blocks.iter().any(is_solid));
    display.type_text("i").unwrap();
    is_in(&mut app, "INSERT");
    app.wait_until(BLOCK, <[Node]>::is_empty);
}

#[test]
fn an_edit_ends_on_the_messages() {
    const EDITOR: &str = ".message-editor .composer-text";
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    let edits = |app: &mut App<'_>, says: &str| {
        app.wait_until(EDITOR, |field| texts(field) == [says] && field[0].focused);
    };
    let ends = |app: &mut App<'_>| {
        app.wait_until(EDITOR, <[Node]>::is_empty);
        stays_on_messages(app);
    };
    open(&mut app, "Priya Castellan");
    send(&mut app, "to be edited");
    key(&app, Key::ESCAPE);
    is_in(&mut app, "NORMAL");
    // From Normal mode, which it stays in.
    let both = Modifiers::CTRL | Modifiers::SHIFT;
    display.key(Key::UP, both).unwrap();
    edits(&mut app, "to be edited");
    display.key(Key::DOWN, both).unwrap();
    ends(&mut app);
    is_in(&mut app, "NORMAL");
    display.type_text("e").unwrap();
    edits(&mut app, "to be edited");
    display.type_text(" x").unwrap();
    key(&app, Key::ENTER);
    ends(&mut app);
    app.wait_until(WORDS, |all| {
        texts(all)
            .last()
            .is_some_and(|text| text.starts_with("to be edited x"))
    });
    display.type_text("e").unwrap();
    edits(&mut app, "to be edited x");
    key(&app, Key::ESCAPE);
    ends(&mut app);
    // Emptied, it is given up too.
    display.type_text("e").unwrap();
    edits(&mut app, "to be edited x");
    display.key('a', Modifiers::CTRL).unwrap();
    key(&app, Key::BACKSPACE);
    edits(&mut app, "");
    key(&app, Key::ESCAPE);
    ends(&mut app);
}

#[test]
fn dd_deletes_a_message_and_stays_among_them() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    open(&mut app, "Priya Castellan");
    on_messages(&mut app);
    let before = app.find(WORDS).unwrap().pop().unwrap().text;
    display.type_text("dd").unwrap();
    app.wait_for(".modal-footer .button.danger");
    key(&app, Key::ENTER);
    app.wait_until(".modal", <[Node]>::is_empty);
    app.wait_until(WORDS, |all| all.last().unwrap().text != before);
    stays_on_messages(&mut app);
}

#[test]
fn escape_stops_a_recording() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    open(&mut app, "Priya Castellan");
    app.click(TEXT).unwrap();
    writes(&mut app);
    display
        .key(Key::from('Y'), Modifiers::CTRL | Modifiers::SHIFT)
        .unwrap();
    app.wait_until(".recorder", |bar| bar.len() == 1 && bar[0].focused);
    key(&app, Key::ESCAPE);
    // It was too short to be kept.
    app.wait_until(".recorder", <[Node]>::is_empty);
    writes(&mut app);
    display
        .key(Key::from('Y'), Modifiers::CTRL | Modifiers::SHIFT)
        .unwrap();
    app.pass(Duration::from_millis(1_500));
    app.wait_until(".recorder-timer", |timer| texts(timer) == ["0:01"]);
    key(&app, Key::ESCAPE);
    app.wait_until(".sd-voice-draft .voice-toggle", |all| {
        all.iter().any(|one| one.focused)
    });
    key(&app, Key::ESCAPE);
    on_messages(&mut app);
    assert_eq!(app.find(".sd-voice-draft").unwrap().len(), 1);
}

#[test]
fn without_its_keys_for_moving_a_letter_goes_on_with_the_draft() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim", "vim-text"]);
    open(&mut app, "Priya Castellan");
    app.click(TEXT).unwrap();
    writes(&mut app);
    display.type_text("abc").unwrap();
    key(&app, Key::ESCAPE);
    is_in(&mut app, "NORMAL");
    let words = app.find(WORDS).unwrap().pop().unwrap();
    app.click_on(&words, Button::Left).unwrap();
    on_messages(&mut app);
    display.type_text("z").unwrap();
    says(&mut app, "abcz");
    is_in(&mut app, "INSERT");
}

/// Whatever sends a message otherwise.
#[test]
fn enter_sends_from_normal_mode_and_with_shift_makes_a_line() {
    for arguments in [&["vim"][..], &["vim", "shift-sends"]] {
        let display = Display::start(1200, 800).unwrap();
        let mut app = demo_with(&display, arguments);
        open(&mut app, "Priya Castellan");
        app.click(TEXT).unwrap();
        writes(&mut app);
        display.type_text("hello").unwrap();
        key(&app, Key::ESCAPE);
        is_in(&mut app, "NORMAL");
        display.key(Key::ENTER, Modifiers::SHIFT).unwrap();
        says(&mut app, "hell\no");
        is_in(&mut app, "NORMAL");
        // How many are drawn can change, as the field takes a line more of the room.
        assert_ne!(texts(&app.find(WORDS).unwrap()).last(), Some(&"hell\no"));
        key(&app, Key::ENTER);
        says(&mut app, "");
        app.wait_until(WORDS, |all| texts(all).last() == Some(&"hell\no"));
    }
}

#[test]
fn the_leader_key_can_be_another() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim", "vim-semicolon"]);
    open(&mut app, "Priya Castellan");
    app.click(TEXT).unwrap();
    writes(&mut app);
    display.type_text("hello world").unwrap();
    key(&app, Key::ESCAPE);
    is_in(&mut app, "NORMAL");
    display.type_text(";s").unwrap();
    app.wait_for(".settings");
    key(&app, Key::ESCAPE);
    app.wait_until(".settings", <[Node]>::is_empty);
    says(&mut app, "hello world");
}

#[test]
fn the_messages_are_scrolled_by_vims_keys() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    open(&mut app, "Priya Castellan");
    fill(&mut app, "dm-priya", 60);
    let pane = app.wait_for(".sd-message-pane");
    let middle = |node: &Node| node.y + node.height / 2.0;
    display.type_text("G").unwrap();
    let newest = on_messages(&mut app);
    // Half a page takes the message with it, at the height it was at.
    let half = |app: &mut App<'_>, key: char, was: &Node| {
        let words = app.find(WORDS).unwrap();
        display.key(key, Modifiers::CTRL).unwrap();
        app.wait_until(WORDS, |now| texts(now) != texts(&words));
        let now = on_messages(app);
        assert!((now.y - was.y).abs() < 40.0, "{was:?} {now:?}");
        now
    };
    let up = half(&mut app, 'u', &newest);
    let up = half(&mut app, 'u', &up);
    let down = half(&mut app, 'd', &up);
    // About a line, with the focus staying on its message.
    let one = down;
    display.key('y', Modifiers::CTRL).unwrap();
    let step = |app: &mut App<'_>, is_there: &dyn Fn(f64) -> bool| {
        app.wait_until(CURRENT, |rows| {
            rows.iter()
                .any(|row| row.focused && is_there(row.y - one.y))
        });
    };
    step(&mut app, &|by| (20.0..60.0).contains(&by));
    display.key('e', Modifiers::CTRL).unwrap();
    step(&mut app, &|by| by.abs() < 3.0);
    display.type_text("kkkzz").unwrap();
    app.wait_until(CURRENT, |rows| {
        let on = rows.iter().find(|row| row.focused);
        on.is_some_and(|on| (middle(on) - middle(&pane)).abs() < 60.0)
    });
}

#[test]
fn started_safely_it_does_not_run_and_stays_switched_on() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim", "safe"]);
    open(&mut app, "Priya Castellan");
    app.click(TEXT).unwrap();
    writes(&mut app);
    key(&app, Key::ESCAPE);
    common::a_while(&mut app);
    assert!(app.find(MODE).unwrap().is_empty());
    display.key(',', Modifiers::CTRL).unwrap();
    app.wait_for(".settings");
    common::press(&mut app, ".settings-item", "Plugins");
    app.wait_until(".settings .", |all| {
        texts(all)
            .iter()
            .any(|text| text.contains("plugins don’t run"))
    });
    app.wait_until(".plugin-card.data-on", |cards| !cards.is_empty());
    picture(&mut app, "vim-safe.png");
    assert!(app.find(MODE).unwrap().is_empty());
}

/// Going to one that is taller than that must not show it whole again: the list would never get past.
#[test]
fn half_pages_go_past_messages_taller_than_that() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    open(&mut app, "Priya Castellan");
    on_messages(&mut app);
    fill(&mut app, "dm-priya", 30);
    app.wait_until(WORDS, ends_with("filler 30"));
    for at in 0..2 {
        let text = format!("tall {at}{}", "\nline".repeat(26));
        app.happens(&json!({"what": "message", "chat": "dm-priya", "text": text}));
        app.wait_until(WORDS, ends_with(&text));
    }
    display.type_text("G").unwrap();
    on_messages(&mut app);
    for (key, is_there) in [('u', "filler 20"), ('d', "tall 1")] {
        for _ in 0..8 {
            display.key(key, Modifiers::CTRL).unwrap();
        }
        let shows = |node: &Node| {
            let is_seen = node.y < 700.0 && node.y + node.height > 60.0;
            let text = node.text.as_deref().unwrap_or_default();
            is_seen && (text.starts_with(is_there) || (key == 'u' && text < is_there))
        };
        let words = app.find(WORDS).unwrap();
        assert!(words.iter().any(shows), "{key}: {:?}", texts(&words));
    }
}

/// Without the messages in between: a long chat would take for ever.
#[test]
fn gg_goes_to_the_first_message_at_once() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    open(&mut app, "Priya Castellan");
    on_messages(&mut app);
    fill(&mut app, "dm-priya", 150);
    app.wait_until(WORDS, ends_with("filler 150"));
    // Only the chats that were open last stay loaded.
    display.type_text("9J").unwrap();
    app.wait_until(OPEN_ROW, |open| texts(open) != ["Priya Castellan"]);
    for _ in 0..8 {
        let before = texts(&app.find(OPEN_ROW).unwrap()).join("");
        display.type_text("K").unwrap();
        app.wait_until(OPEN_ROW, |open| {
            !open.is_empty() && texts(open).join("") != before
        });
    }
    open(&mut app, "Priya Castellan");
    app.wait_until(WORDS, ends_with("filler 150"));
    display.type_text("G").unwrap();
    app.wait_until(CURRENT, |rows| rows.iter().any(|row| row.focused));
    display.type_text("gg").unwrap();
    app.wait_until(WORDS, |words| {
        !words.is_empty() && texts(words).iter().all(|text| !text.starts_with("filler"))
    });
    on_messages(&mut app);
}

#[test]
fn zt_and_zb_put_a_message_at_the_top_and_the_bottom() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    open(&mut app, "Priya Castellan");
    fill(&mut app, "dm-priya", 60);
    app.wait_until(WORDS, ends_with("filler 60"));
    let pane = app.wait_for(".sd-message-pane");
    display.type_text("G").unwrap();
    on_messages(&mut app);
    // Far enough from the end for it to come to the top.
    for _ in 0..2 {
        display.key('u', Modifiers::CTRL).unwrap();
        on_messages(&mut app);
    }
    display.type_text("zt").unwrap();
    let is_near = |a: f64, b: f64| (a - b).abs() < 3.0;
    app.wait_until(CURRENT, |rows| {
        rows.iter().any(|row| row.focused && is_near(row.y, pane.y))
    });
    display.type_text("zb").unwrap();
    app.wait_until(CURRENT, |rows| {
        let on = rows.iter().find(|row| row.focused);
        on.is_some_and(|on| is_near(on.y + on.height, pane.y + pane.height))
    });
}

/// The focus is on what was clicked then, or nowhere.
#[test]
fn a_space_with_no_chat_open_is_left_by_vims_keys() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["vim"]);
    open(&mut app, "Priya Castellan");
    on_messages(&mut app);
    first_space(&mut app);
    app.wait_until(OPEN_ROW, <[Node]>::is_empty);
    let rows = app.find(".sd-conversation-row .title").unwrap();
    display.type_text("J").unwrap();
    let titles = texts(&rows)
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    app.wait_until(OPEN_ROW, |open| {
        open.len() == 1
            && open[0]
                .text
                .as_ref()
                .is_some_and(|open| titles.contains(open))
    });
    on_messages(&mut app);
}
