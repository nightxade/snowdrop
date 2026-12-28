//! The names and pictures of people, and their safety numbers.

use serde_json::json;
use snowdrop_journey::{App, Key, Node};

use crate::common::{key, press, texts};
use crate::steps::{closed, open_chat, open_titled, row, shows, tells};
use crate::world::{Contact, World, picture};

const CHAT: &str = ".chat-title-text";
const PICTURE: &str = ".sd-conversation-row .image.data-shown";
const VERIFIED: &str = ".sd-chat-header .verified";

#[test]
fn a_contacts_profile_name_and_picture_show_in_the_chat_list_and_the_chat() {
    let world = World::new();
    let ada = world.contact();
    let profile = json!({
        "given_name": "Ada", "family_name": "Lovelace", "avatar": picture(),
    });
    ada.does("profile", profile);
    let mut app = world.open();
    ada.says("hello");
    open_titled(&mut app, "Ada Lovelace");
    app.wait_until(PICTURE, |all| all.len() == 1);
    app.wait_until(CHAT, |all| texts(all) == ["Ada Lovelace"]);
    app.wait_until(".message-row .image.data-shown", |all| all.len() == 1);
}

#[test]
fn our_phones_contact_list_names_and_pictures_a_contact() {
    let world = World::new();
    let phone = world.phone();
    let ada = world.contact();
    let mut app = world.open();
    ada.says("hello");
    open_chat(&mut app, &ada);
    let name = "Ada from my phone";
    phone.syncs_contacts(&json!([{ "contact": ada.n, "name": name, "avatar": picture() }]));
    app.wait_until(CHAT, |all| texts(all) == [name]);
    row(&mut app, |title| title == name);
    app.wait_until(PICTURE, |all| all.len() == 1);
}

#[test]
fn a_contact_who_renames_themself_shows_under_the_new_name_with_a_line() {
    let world = World::new();
    let phone = world.phone();
    let (ada, bo) = (world.contact(), world.contact());
    ada.does("profile", json!({ "given_name": "Ada" }));
    let mut app = world.open();
    ada.says("hello");
    open_titled(&mut app, "Ada");
    shows(&mut app, "hello");
    ada.does("profile", json!({ "given_name": "Countess" }));
    // That has the contacts listed anew.
    phone.syncs_contacts(&json!([{ "contact": bo.n, "name": "Bo" }]));
    app.wait_until(CHAT, |all| texts(all) == ["Countess"]);
    tells(&mut app, "changed their");
}

/// Opens the safety number of the open chat, which is marked so.
fn safety_number(app: &mut App<'_>, state: &str) {
    app.click(".chat-title").unwrap();
    press(app, ".about-chat .button .", "View safety number");
    app.wait_until(".safety-card .hint", |all| texts(all) == [state]);
}

#[test]
fn a_safety_number_marked_verified_is_unverified_again_after_the_contact_reinstalls() {
    let world = World::new();
    let phone = world.phone();
    let ada: Contact = world.contact();
    let mut app = world.open();
    ada.says("hello");
    open_chat(&mut app, &ada);
    shows(&mut app, "hello");
    safety_number(&mut app, "Not verified");
    app.click(".safety-card .button").unwrap();
    app.wait_until(".safety-card .hint", |all| texts(all) == ["Verified"]);
    key(&app, Key::ESCAPE);
    closed(&mut app);
    app.wait_for(VERIFIED);
    phone.is_told("verified", |one| {
        one["aci"] == ada.id && one["state"] == "VERIFIED"
    });

    ada.does("reinstall", json!({}));
    ada.says("new phone");
    shows(&mut app, "new phone");
    app.wait_until(VERIFIED, <[Node]>::is_empty);
    safety_number(&mut app, "Not approved yet");
}
