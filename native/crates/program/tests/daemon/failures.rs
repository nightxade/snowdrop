//! When sending goes wrong.

use serde_json::json;
use snowdrop_journey::{Key, Node};

use crate::common::{key, press, texts};
use crate::steps::{answer, closed, open_chat, send, shows, write};
use crate::world::World;

const ACTIONS: &str = ".message-row .note-action .";

#[test]
fn a_send_the_server_refuses_fails_and_retry_delivers_it() {
    let world = World::new();
    let ada = world.contact();
    let mut app = world.open();
    ada.says("hi");
    open_chat(&mut app, &ada);
    shows(&mut app, "hi");
    // What goes the same way first: a refusal is to meet the message.
    ada.gets("receipt", |_| true);
    write(&mut app, "please arrive");
    ada.gets("typing", |one| one["typing"] == "started");
    // One for the end of the typing, and one for the message.
    world.signal(&json!({
        "cmd": "fail_next", "verb": "PUT", "path": format!("/v1/messages/{}", ada.id),
        "status": 500, "times": 2,
    }));
    key(&app, Key::ENTER);
    app.wait_until(ACTIONS, |all| texts(all).contains(&"Retry"));
    assert_eq!(ada.count("please arrive"), 0);
    press(&mut app, ACTIONS, "Retry");
    ada.gets_text("please arrive");
    app.wait_until(ACTIONS, |all| !texts(all).contains(&"Retry"));
    shows(&mut app, "please arrive");
    assert_eq!(ada.count("please arrive"), 1);
}

#[test]
fn send_anyway_after_a_contacts_key_changed_accepts_the_new_key_and_delivers_the_message() {
    let world = World::new();
    let ada = world.contact();
    let mut app = world.open();
    ada.says("hello");
    open_chat(&mut app, &ada);
    send(&mut app, "ping");
    ada.gets_text("ping");
    ada.does("reinstall", json!({}));
    ada.says("i am new here");
    shows(&mut app, "i am new here");
    write(&mut app, "are you there?");
    key(&app, Key::ENTER);
    app.wait_until(".modal .button .", |all| {
        texts(all).contains(&"Send anyway")
    });
    assert_eq!(ada.count("are you there?"), 0);
    answer(&mut app, "Send anyway");
    ada.gets_text("are you there?");
    closed(&mut app);
    app.wait_until(ACTIONS, <[Node]>::is_empty);
    assert_eq!(ada.count("are you there?"), 1);
}
