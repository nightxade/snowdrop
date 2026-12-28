//! Our own account: linking it, its profile, and the settings it shares with our phone.

use std::thread::sleep;
use std::time::Duration;

use serde_json::{Value, json};
use snowdrop_journey::{App, Button, Key, Modifiers, Node};

use crate::common::{ROW, key, press, texts, titled};
use crate::steps::{open_chat, open_titled, photo_is_picked, row_of, select_all, shows, write};
use crate::world::{Contact, Phone, World};

/// Opens a page of the settings over the chat with `ada`.
fn settings<'a>(world: &'a World, ada: &Contact, page: &str) -> App<'a> {
    world.has_profile();
    let mut app = world.open();
    ada.says("hi");
    open_chat(&mut app, ada);
    shows(&mut app, "hi");
    app.display.key(',', Modifiers::CTRL).unwrap();
    press(&mut app, ".settings-item .", page);
    app.wait_until(".settings-page-title", |all| texts(all) == [page]);
    app
}

fn leave_settings(app: &mut App<'_>) {
    key(app, Key::ESCAPE);
    app.wait_until(".settings", <[Node]>::is_empty);
}

fn save(app: &mut App<'_>) {
    press(app, ".settings .button .", "Save");
    app.wait_until(".settings .", |all| texts(all).contains(&"Saved."));
}

/// How often our profile was written to the server, and what it was last.
fn profile(world: &World) -> (u64, Value) {
    let written = world.signal(&json!({ "cmd": "profile_writes" }));
    (written["count"].as_u64().unwrap(), written["last"].clone())
}

/// Replaces what is in one of the fields of the profile.
fn fill(app: &mut App<'_>, at: usize, text: &str) {
    let fields = app.wait_until(".profile-form .field .input", |all| all.len() > at);
    app.click_on(&fields[at], Button::Left).unwrap();
    app.wait_until(".profile-form .field .input", |all| all[at].focused);
    select_all(app);
    app.display.type_text(text).unwrap();
}

#[test]
fn editing_our_profile_name_writes_it_to_the_server_and_shows_in_the_app() {
    let world = World::new();
    let ada = world.contact();
    let mut app = settings(&world, &ada, "My profile");
    let (before, _) = profile(&world);
    fill(&mut app, 0, "Priya");
    fill(&mut app, 1, "Raman");
    save(&mut app);
    assert!(profile(&world).0 > before);
    leave_settings(&mut app);
    app.wait_until(".sd-user-panel .", |all| {
        texts(all).iter().any(|text| text.contains("Priya"))
    });
}

#[test]
fn choosing_a_profile_photo_writes_an_avatar_and_shows_it() {
    let world = World::new();
    let ada = world.contact();
    world.computer.has_picture("me.png");
    let mut app = settings(&world, &ada, "My profile");
    let (before, _) = profile(&world);
    // Without a first name there is no saving, and ours comes some time after the page.
    fill(&mut app, 0, "Old");
    app.click(".photo-actions .button").unwrap();
    photo_is_picked(&mut app);
    save(&mut app);
    let (count, last) = profile(&world);
    assert!(count > before && !last["avatar"].is_null(), "{last}");
    leave_settings(&mut app);
    app.wait_for(".sd-user-panel .image.data-shown");
}

/// Opens the settings that the phone shares, all of them on, and switches one off.
fn switch_off<'a>(world: &'a World, phone: &Phone, ada: &Contact, label: &str) -> App<'a> {
    let mut app = settings(world, ada, "Privacy & security");
    app.wait_until(".settings .", |all| {
        texts(all)
            .iter()
            .any(|text| text.contains("Synced with your phone"))
    });
    phone.syncs_settings();
    app.wait_until(".switch-row.data-checked", |all| all.len() >= 3);
    // It is further down than the window is high.
    app.hover(".settings-page-title").unwrap();
    let place = |all: &[Node]| {
        let is_it = |one: &&Node| one.text.as_deref() == Some(label);
        all.iter().find(is_it).map(|one| one.y)
    };
    app.scroll_until(1, ".setting-label", |all| {
        place(all).is_some_and(|y| y < 700.0)
    });
    let y = place(&app.find(".setting-label").unwrap()).unwrap();
    let mut switches = app.find(".switch-row").unwrap();
    // It is beside its label.
    switches.sort_by(|a, b| (a.y - y).abs().total_cmp(&(b.y - y).abs()));
    app.click_on(&switches[0], Button::Left).unwrap();
    app
}

#[test]
fn turning_off_read_receipts_in_settings_is_synced_to_our_phone() {
    let world = World::new();
    let phone = world.phone();
    let ada = world.contact();
    let _app = switch_off(&world, &phone, &ada, "Send read receipts");
    phone.is_told("configuration", |one| one["read_receipts"] == false);
}

#[test]
fn turning_off_typing_indicators_is_synced_to_our_phone_and_stops_telling_contacts() {
    let world = World::new();
    let phone = world.phone();
    let ada = world.contact();
    let mut app = switch_off(&world, &phone, &ada, "Send typing indicators");
    phone.is_told("configuration", |one| one["typing_indicators"] == false);
    leave_settings(&mut app);
    write(&mut app, "typing in private");
    // It would be told at once.
    sleep(Duration::from_millis(1500));
    assert!(ada.sent("typing").is_empty());
}

/// Links the program to the phone, as its user does.
fn link(world: &World) -> App<'_> {
    let mut app = world.begin();
    app.wait_until(".welcome-choice", |all| {
        all.first().is_some_and(|one| one.focused)
    });
    key(&app, Key::ENTER);
    titled(&mut app, "Link Snowdrop to your phone");
    app.wait_until(".first-form .field .", |all| all[0].focused);
    key(&app, Key::ENTER);
    app.wait_for(".link-code .qr");
    world.approve_link();
    app.wait_until(".link-code", <[Node]>::is_empty);
    app
}

#[test]
fn linking_snowdrop_to_a_phone_shows_a_code_and_opens_the_account_once_scanned() {
    let world = World::unlinked();
    world.phone();
    let mut app = link(&world);
    app.wait_for(".sd-sidebar");
    let ada = world.contact();
    ada.says("welcome aboard");
    row_of(&mut app, &ada);
}

#[test]
fn linking_to_a_phone_that_hands_over_its_history_shows_the_older_messages() {
    let world = World::unlinked();
    world.phone_with(true);
    let mut app = link(&world);
    app.wait_until(ROW, |all| !all.is_empty());
    open_titled(&mut app, "Ada");
    // One of them has a time that makes no sense, which costs the others nothing.
    for text in ["hello", "reply", "see attached"] {
        shows(&mut app, text);
    }
}
