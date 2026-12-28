//! Each kind of message someone can send, and what the user sees of it.

use std::time::{Duration, Instant};

use serde_json::json;
use snowdrop_journey::{App, Node};

use crate::common::texts;
use crate::steps::{LINES, open_chat, send, shows, shows_no, tells};
use crate::world::{Contact, PACK, World, picture};

/// Opens the chat with `ada`, who said this.
fn chat<'a>(world: &'a World, ada: &Contact, said: &str) -> App<'a> {
    let mut app = world.open();
    ada.says(said);
    open_chat(&mut app, ada);
    shows(&mut app, said);
    app
}

#[test]
fn a_contact_quoting_our_message_shows_the_quote_above_their_reply() {
    let world = World::new();
    let ada = world.contact();
    let mut app = chat(&world, &ada, "hello");
    send(&mut app, "dinner at eight?");
    let ours = ada.gets_text("dinner at eight?")["timestamp"].clone();
    let quote = json!({
        "text": "yes please", "quote_timestamp": ours, "quote_text": "dinner at eight?",
    });
    ada.does("quotes", quote);
    shows(&mut app, "yes please");
    app.wait_until(".message-row .quote .", |all| {
        texts(all)
            .iter()
            .any(|text| text.contains("dinner at eight?"))
    });
}

#[test]
fn a_mention_of_us_shows_as_a_mention() {
    let world = World::new();
    let ada = world.contact();
    let mut app = chat(&world, &ada, "hello");
    ada.does(
        "mentions",
        json!({ "text": "\u{fffc} is here", "start": 0, "length": 1 }),
    );
    app.wait_for(".message-row.data-mention");
    let said = shows(&mut app, "is here").text.unwrap();
    assert!(said.trim_start().starts_with('@'), "{said:?}");
}

#[test]
fn a_file_and_an_image_from_a_contact_show_in_the_chat() {
    let world = World::new();
    let ada = world.contact();
    let mut app = chat(&world, &ada, "files coming");
    let file = json!({
        "name": "minutes.txt", "content_type": "text/plain", "text": "the minutes", "size": 64,
    });
    ada.does("attaches", file);
    shows(&mut app, "the minutes");
    app.wait_until(".message-row .file-name", |all| {
        texts(all) == ["minutes.txt"]
    });
    ada.does("attaches", dot(false));
    shows(&mut app, "a picture");
    app.wait_for(".media-tile.data-state-ready");
}

fn dot(view_once: bool) -> serde_json::Value {
    json!({
        "name": "dot.png", "content_type": "image/png", "text": "a picture", "data": picture(),
        "view_once": view_once,
    })
}

#[test]
fn a_contacts_edit_replaces_their_text_and_marks_it_edited() {
    let world = World::new();
    let ada = world.contact();
    let mut app = world.open();
    let first = ada.says("meet at sevn");
    open_chat(&mut app, &ada);
    shows(&mut app, "meet at sevn");
    ada.does(
        "edits",
        json!({ "target_timestamp": first, "text": "meet at seven" }),
    );
    shows(&mut app, "meet at seven");
    app.wait_for(".edited");
    shows_no(&mut app, "meet at sevn");
}

#[test]
fn a_contact_deleting_their_message_leaves_a_deleted_line() {
    let world = World::new();
    let ada = world.contact();
    let mut app = world.open();
    let first = ada.says("oops wrong chat");
    open_chat(&mut app, &ada);
    shows(&mut app, "oops wrong chat");
    ada.does("deletes", json!({ "target_timestamp": first }));
    app.wait_until(".message-row .deleted", |all| {
        texts(all) == ["This message was deleted."]
    });
    shows_no(&mut app, "oops wrong chat");
}

#[test]
fn a_sticker_from_a_contact_is_drawn_in_the_chat() {
    let world = World::new();
    let ada = world.contact();
    world.sticker_pack(false);
    let mut app = chat(&world, &ada, "look");
    let sticker = json!({
        "pack_id": PACK, "pack_key": "bc".repeat(32), "sticker_id": 0, "emoji": "😀",
    });
    ada.does("sticks", sticker);
    app.wait_for(".sd-sticker .image.data-shown");
    // Its pack was found, too.
    app.click(".sticker-open").unwrap();
    app.wait_until(".modal .", |all| {
        let said = texts(all);
        said.contains(&"Journey pack") && said.iter().any(|text| text.contains("1 sticker"))
    });
}

#[test]
fn a_contact_setting_the_disappearing_timer_shows_a_line_in_the_chat() {
    let world = World::new();
    let ada = world.contact();
    let mut app = chat(&world, &ada, "hi");
    ada.does("timer", json!({ "seconds": 3600 }));
    tells(&mut app, "1 hour");
}

#[test]
fn a_message_under_a_disappearing_timer_goes_when_its_time_is_up_after_it_is_read() {
    let world = World::new();
    let ada = world.contact();
    let mut app = chat(&world, &ada, "stays");
    ada.does(
        "says",
        json!({ "text": "here and gone", "expire_timer": 3 }),
    );
    shows(&mut app, "here and gone");
    let read = Instant::now();
    shows_no(&mut app, "here and gone");
    assert!(read.elapsed() > Duration::from_secs(2), "it went too soon");
    shows(&mut app, "stays");
}

#[test]
fn a_voice_note_from_a_contact_is_drawn_as_a_voice_note() {
    let world = World::new();
    let ada = world.contact();
    let mut app = chat(&world, &ada, "listen");
    let note = json!({
        "name": "voice.aac", "content_type": "audio/aac", "text": "a voice note", "size": 64,
        "voice_note": true,
    });
    ada.does("attaches", note);
    shows(&mut app, "a voice note");
    app.wait_for(".voice-player");
    assert!(app.find(".file-card").unwrap().is_empty());
}

#[test]
fn a_view_once_picture_says_to_open_it_on_the_phone_and_shows_no_picture() {
    let world = World::new();
    let ada = world.contact();
    let mut app = chat(&world, &ada, "one look");
    ada.does("attaches", dot(true));
    app.wait_until(".message-row .", |all| {
        texts(all).iter().any(|text| text.contains("View-once"))
    });
    assert!(app.find(".media-tile").unwrap().is_empty());
}

#[test]
fn a_contact_who_reinstalls_shows_one_safety_number_line_then_their_message() {
    let world = World::new();
    let ada = world.contact();
    let mut app = chat(&world, &ada, "hello");
    send(&mut app, "ping");
    ada.gets_text("ping");
    ada.does("reinstall", json!({}));
    // One line, however many messages come under the new key, and nothing about an unreadable one.
    let one_line = |all: &[Node]| {
        let is_it = |line: &str| line.contains("Safety Number with") && line.contains("changed");
        matches!(texts(all)[..], [line] if is_it(line))
    };
    for text in ["i am new here", "and again"] {
        ada.says(text);
        shows(&mut app, text);
        app.wait_until(LINES, one_line);
    }
    // Nothing goes to her before we said that this is fine.
    crate::steps::write(&mut app, "are you there?");
    crate::common::key(&app, snowdrop_journey::Key::ENTER);
    app.wait_until(".modal .button .", |all| {
        texts(all).contains(&"Send anyway")
    });
    assert_eq!(ada.count("are you there?"), 0);
}
