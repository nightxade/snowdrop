//! What goes along with messages: a timer, stickers, files that are dropped again, and previews of
//! links.

use std::fs;

use serde_json::json;
use snowdrop_journey::{App, Button, Key};

use crate::common::{key, texts};
use crate::steps::{choose, open_chat, row_of, shows, tells, write};
use crate::world::{Contact, PACK, World, picture, until};

const STORY: &str = "https://journey.example.com/story";

fn chat<'a>(world: &'a World, ada: &Contact) -> App<'a> {
    let mut app = world.open();
    ada.says("hi");
    open_chat(&mut app, ada);
    shows(&mut app, "hi");
    app
}

#[test]
fn setting_the_disappearing_timer_tells_the_contact_and_shows_a_line() {
    let world = World::new();
    let ada = world.contact();
    let mut app = chat(&world, &ada);
    let row = row_of(&mut app, &ada);
    app.click_on(&row, Button::Right).unwrap();
    choose(&mut app, "Disappearing messages");
    choose(&mut app, "1 hour");
    ada.gets("timer_update", |one| one["timer_update"] == 3600);
    tells(&mut app, "You set");
}

#[test]
fn a_sticker_picked_from_the_picker_reaches_the_contact_as_that_sticker() {
    let world = World::new();
    let ada = world.contact();
    world.takes_files();
    world.sticker_pack(true);
    let mut app = chat(&world, &ada);
    app.click(".composer-stickers").unwrap();
    app.wait_for(".sd-sticker-cell");
    app.click(".sd-sticker-cell").unwrap();
    let sent = ada.gets("sticker", |_| true)["sticker"].clone();
    assert_eq!(sent["pack_id"], PACK);
    assert_eq!(sent["sticker_id"], 0);
    app.wait_for(".sd-sticker .image.data-shown");
}

#[test]
fn an_attachment_of_a_message_deleted_for_everyone_is_dropped_by_the_daemon() {
    let world = World::new();
    let ada = world.contact();
    let mut app = chat(&world, &ada);
    let kept = || {
        let files = fs::read_dir(world.account.join("attachments"))
            .into_iter()
            .flatten();
        files.count()
    };
    let sent = ada.does(
        "attaches",
        json!({
            "name": "dot.png", "content_type": "image/png", "text": "a picture", "data": picture(),
        }),
    );
    app.wait_for(".media-tile.data-state-ready");
    assert!(kept() > 0);
    ada.does("deletes", json!({ "target_timestamp": sent }));
    app.wait_until(".message-row .deleted", |all| all.len() == 1);
    until("the daemon to drop the file", || {
        (kept() == 0).then_some(())
    });
}

fn has_card(app: &mut App<'_>, title: &str) {
    app.wait_until(".message-row .link-card .link-title", |all| {
        texts(all) == [title]
    });
    app.wait_for(".message-row .link-card .image.data-shown");
}

#[test]
fn a_link_we_send_carries_its_preview_to_the_contact() {
    let world = World::new();
    let phone = world.phone();
    world.takes_files();
    let ada = world.contact();
    let mut app = chat(&world, &ada);
    phone.syncs_settings();
    write(&mut app, &format!("look {STORY}"));
    app.wait_until(".link-bar-title", |all| {
        texts(all) == ["Story at journey.example.com"]
    });
    key(&app, Key::ENTER);
    let sent = ada.gets("previews", |_| true);
    let preview = json!([{
        "url": STORY, "title": "Story at journey.example.com",
        "description": "A page made up for a journey", "image": true,
    }]);
    assert_eq!(sent["previews"], preview);
    has_card(&mut app, "Story at journey.example.com");
}

#[test]
fn a_link_preview_a_contact_sends_shows_as_a_card() {
    let world = World::new();
    let ada = world.contact();
    let mut app = chat(&world, &ada);
    let preview = json!({
        "url": STORY, "title": "A long read", "description": "About snowdrops",
        "image": picture(),
    });
    ada.does(
        "says",
        json!({ "text": format!("read {STORY}"), "preview": preview }),
    );
    has_card(&mut app, "A long read");
}
