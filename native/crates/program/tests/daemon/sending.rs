//! Each thing the user can send from a chat, and what the other end gets.

use std::thread::sleep;
use std::time::Duration;

use serde_json::json;
use snowdrop_journey::{App, Button, Key, Modifiers, Node};

use crate::common::{key, texts};
use crate::steps::{
    COMPOSER, WORDS, answer, choose, closed, go_to, open_chat, open_titled, row_of, select_all,
    send, shows, shows_no, write,
};
use crate::world::{Contact, World};

/// Opens the chat with `ada`, who said this. When that was, is what it is named by.
fn chat<'a>(world: &'a World, ada: &Contact, said: &str) -> (App<'a>, u64) {
    let mut app = world.open();
    let sent = ada.says(said);
    open_chat(&mut app, ada);
    shows(&mut app, said);
    (app, sent)
}

#[test]
fn a_reply_reaches_the_contact_as_a_quote_of_their_message() {
    let world = World::new();
    let ada = world.contact();
    let (mut app, theirs) = chat(&world, &ada, "which day suits you");
    go_to(&mut app, 0);
    key(&app, 'r'.into());
    app.wait_for(".sd-reply-bar");
    app.display.type_text("tuesday works").unwrap();
    key(&app, Key::ENTER);
    shows(&mut app, "tuesday works");
    app.wait_until(".message-row .quote .", |all| {
        texts(all).contains(&"which day suits you")
    });
    let sent = ada.gets("quote", |one| one["text"] == "tuesday works");
    assert_eq!(sent["quote"]["id"], theirs);
    assert_eq!(sent["quote"]["author"], ada.id);
}

#[test]
fn an_edit_reaches_the_contact_as_an_edit_of_the_message() {
    let world = World::new();
    let ada = world.contact();
    let (mut app, _) = chat(&world, &ada, "hi");
    send(&mut app, "see you at nine");
    let original = ada.gets_text("see you at nine")["timestamp"].clone();
    key(&app, Key::UP);
    let editor = ".message-editor .composer-text";
    app.wait_until(editor, |all| all.first().is_some_and(|one| one.focused));
    key(&app, Key::END);
    app.display.type_text(" sharp").unwrap();
    key(&app, Key::ENTER);
    app.wait_until(editor, <[Node]>::is_empty);
    shows(&mut app, "see you at nine sharp");
    app.wait_for(".edited");
    let edit = ada.gets("edit", |_| true)["edit"].clone();
    assert_eq!(edit["target_timestamp"], original);
    assert_eq!(edit["text"], "see you at nine sharp");
}

#[test]
fn deleting_for_everyone_reaches_the_contact_as_a_delete_of_the_message() {
    let world = World::new();
    let ada = world.contact();
    let (mut app, _) = chat(&world, &ada, "hi");
    send(&mut app, "wrong chat, sorry");
    let original = ada.gets_text("wrong chat, sorry")["timestamp"].clone();
    go_to(&mut app, 0);
    key(&app, Key::DELETE);
    answer(&mut app, "Delete for everyone");
    closed(&mut app);
    app.wait_until(".message-row .deleted", |all| {
        texts(all) == ["You deleted this message."]
    });
    assert_eq!(ada.gets("delete", |_| true)["delete"], original);
}

/// Has the user choose this file, and sends it with this text.
fn send_file(world: &World, app: &mut App<'_>, name: &str, size: usize, text: &str) {
    world.computer.has_file(name, &vec![0; size]);
    app.click(".composer-more").unwrap();
    choose(app, "Upload a file");
    app.wait_until(".tray-name", |all| texts(all) == [name]);
    write(app, text);
    key(app, Key::ENTER);
    shows(app, text);
    app.wait_until(".message-row .file-name", |all| texts(all).contains(&name));
}

#[test]
fn a_file_with_a_caption_reaches_the_contact_as_an_attachment() {
    let world = World::new();
    let ada = world.contact();
    world.takes_files();
    let (mut app, _) = chat(&world, &ada, "can you send the notes");
    send_file(&world, &mut app, "notes.txt", 23, "here they are");
    let sent = ada.gets("attachments", |one| one["text"] == "here they are");
    let [file] = &sent["attachments"].as_array().unwrap()[..] else {
        panic!("{sent}");
    };
    assert_eq!(file["file_name"], "notes.txt");
    assert_eq!(file["content_type"], "text/plain");
}

#[test]
fn a_20_mb_video_reaches_the_contact() {
    const SIZE: usize = 20 * 1024 * 1024;
    let world = World::new();
    let ada = world.contact();
    world.takes_files();
    let (mut app, _) = chat(&world, &ada, "send me the clip");
    world.computer.has_file("clip.mp4", &vec![0; SIZE]);
    app.click(".composer-more").unwrap();
    choose(&mut app, "Upload a file");
    app.wait_until(".tray-name", |all| texts(all) == ["clip.mp4"]);
    write(&mut app, "the clip");
    key(&app, Key::ENTER);
    let sent = ada.gets("attachments", |one| one["text"] == "the clip");
    let file = &sent["attachments"][0];
    assert_eq!(file["file_name"], "clip.mp4");
    assert_eq!(file["content_type"], "video/mp4");
    assert_eq!(file["size"], SIZE);
}

#[test]
fn typing_in_the_composer_tells_the_contact_and_stops_when_the_draft_is_emptied() {
    let world = World::new();
    let ada = world.contact();
    let (mut app, _) = chat(&world, &ada, "hello");
    write(&mut app, "abc");
    ada.gets("typing", |one| one["typing"] == "started");
    select_all(&app);
    key(&app, Key::BACKSPACE);
    ada.gets("typing", |one| one["typing"] == "stopped");
}

#[test]
fn opening_a_chat_sends_read_receipts_for_the_messages_in_it_and_tells_our_phone() {
    let world = World::new();
    let ada = world.contact();
    let phone = world.phone();
    let mut app = world.open();
    let both = [ada.says("one"), ada.says("two")];
    row_of(&mut app, &ada);
    app.wait_for(".sd-conversation-row.data-unread");
    app.wait_until(".sd-conversation-row .preview", |all| texts(all) == ["two"]);
    open_chat(&mut app, &ada);
    app.wait_until(".sd-conversation-row.data-unread", <[Node]>::is_empty);
    let names_both = |stamps: &serde_json::Value| {
        let stamps = stamps.as_array().unwrap();
        both.iter().all(|one| stamps.contains(&json!(one)))
    };
    ada.gets("receipt", |one| {
        one["receipt"]["type"] == "read" && names_both(&one["receipt"]["timestamps"])
    });
    phone.is_told("read", |one| names_both(&one["timestamps"]));
}

#[test]
fn a_mention_picked_in_a_group_reaches_the_members_as_a_mention() {
    let world = World::new();
    let (ada, bo) = (world.contact(), world.contact());
    let club = world.group("Book club", &ada, &[&bo]);
    let mut app = world.open();
    club.says(&ada, "welcome");
    open_titled(&mut app, "Book club");
    write(&mut app, "hi @");
    app.wait_until(".suggestion", |all| all.len() == 2);
    key(&app, Key::TAB);
    app.wait_until(".suggestion", <[Node]>::is_empty);
    app.display.type_text("see you").unwrap();
    key(&app, Key::ENTER);
    shows(&mut app, "see you");
    let sent = bo.gets("body_ranges", |one| {
        one["text"]
            .as_str()
            .is_some_and(|text| text.ends_with("see you"))
    });
    let named = &sent["body_ranges"][0]["mention"];
    assert!([&ada, &bo].iter().any(|one| *named == one.id), "{sent}");
}

#[test]
fn a_reaction_from_the_hover_bar_reaches_the_contact_and_can_be_taken_back() {
    let world = World::new();
    let ada = world.contact();
    let (mut app, theirs) = chat(&world, &ada, "big news");
    let react = |app: &mut App<'_>| {
        let message = shows(app, "big news");
        app.hover_on(&message).unwrap();
        let quick = app.wait_until(".quick-reaction", |all| !all.is_empty());
        app.click_on(&quick[0], Button::Left).unwrap();
    };
    react(&mut app);
    let sent = ada.gets("reaction", |_| true)["reaction"].clone();
    assert_eq!(sent["remove"], false);
    assert_eq!(sent["target_timestamp"], theirs);
    assert_eq!(sent["target_author"], ada.id);
    app.wait_for(".reaction.data-mine");
    app.hover(COMPOSER).unwrap();
    react(&mut app);
    let back = ada.gets("reaction", |one| one["reaction"]["remove"] == true);
    assert_eq!(back["reaction"]["emoji"], sent["emoji"]);
    app.wait_until(".reaction", <[Node]>::is_empty);
}

#[test]
fn sending_in_a_long_daemon_chat_shows_the_message_with_no_further_input() {
    let world = World::new();
    let ada = world.contact();
    let mut app = world.open();
    for n in 1..=40 {
        ada.says(&format!("history {n}"));
    }
    open_chat(&mut app, &ada);
    shows(&mut app, "history 40");
    let in_view = |app: &mut App<'_>| {
        let pane = app.wait_for(".sd-message-pane");
        let last = shows(app, "a message that must be seen");
        last.y >= pane.y && last.y + last.height <= pane.y + pane.height
    };
    write(&mut app, "a message that must be seen");
    key(&app, Key::ENTER);
    shows(&mut app, "a message that must be seen");
    // It stays there while it goes out, comes back and is received.
    for _ in 0..30 {
        assert!(in_view(&mut app));
        sleep(Duration::from_millis(30));
    }
    ada.gets_text("a message that must be seen");
    app.wait_until(".message-row.data-pending", <[Node]>::is_empty);
    assert!(in_view(&mut app));
}

#[test]
fn deleting_a_message_for_me_removes_it_here_and_tells_our_phone() {
    let world = World::new();
    let ada = world.contact();
    let phone = world.phone();
    let mut app = world.open();
    ada.says("keep this");
    ada.says("lose this");
    open_chat(&mut app, &ada);
    shows(&mut app, "lose this");
    go_to(&mut app, 0);
    app.display.key(Key::F10, Modifiers::SHIFT).unwrap();
    choose(&mut app, "Delete for me");
    answer(&mut app, "Delete for me");
    shows_no(&mut app, "lose this");
    app.wait_until(WORDS, |all| texts(all) == ["keep this"]);
    phone.is_told("deleteForMe", |_| true);
    assert!(ada.sent("delete").is_empty());
}
