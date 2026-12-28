//! People we are not yet in touch with, and people we block: what our phone is told of it.

use serde_json::{Value, json};
use snowdrop_journey::{App, Button, Node};

use crate::common::{press, texts};
use crate::steps::{COMPOSER, TITLES, answer, choose, closed, open_chat, row_of, shows};
use crate::world::{Contact, World, until};

const ANSWERS: &str = ".request-actions .button .";

/// Opens the request of someone who said this.
fn request<'a>(world: &'a World, stranger: &Contact) -> App<'a> {
    let mut app = world.open();
    stranger.says("hello, is this the right number");
    let row = row_of(&mut app, stranger);
    app.click_on(&row, Button::Left).unwrap();
    app.wait_for(".request-bar");
    app
}

#[test]
fn accepting_a_message_request_opens_the_chat_and_tells_our_phone() {
    let world = World::new();
    let stranger = world.stranger();
    let phone = world.phone();
    let mut app = request(&world, &stranger);
    press(&mut app, ANSWERS, "Accept");
    app.wait_for(COMPOSER);
    assert!(app.find(".request-bar").unwrap().is_empty());
    phone.is_told("messageRequestResponse", |one| {
        one["type"] == "Some(ACCEPT)"
    });
}

#[test]
fn deleting_a_message_request_removes_the_chat_and_tells_our_phone() {
    let world = World::new();
    let stranger = world.stranger();
    let phone = world.phone();
    let mut app = request(&world, &stranger);
    press(&mut app, ANSWERS, "Delete");
    answer(&mut app, "Delete");
    app.wait_until(TITLES, <[Node]>::is_empty);
    phone.is_told("messageRequestResponse", |one| {
        one["type"] == "Some(DELETE)"
    });
}

#[test]
fn blocking_a_contact_and_unblocking_them_reaches_our_phone_both_times() {
    let world = World::new();
    let ada = world.contact();
    let phone = world.phone();
    let mut app = world.open();
    ada.says("hello");
    open_chat(&mut app, &ada);
    shows(&mut app, "hello");
    let row = row_of(&mut app, &ada);
    app.click_on(&row, Button::Right).unwrap();
    choose(&mut app, "Block");
    answer(&mut app, "Block");
    closed(&mut app);
    app.wait_until(ANSWERS, |all| texts(all).contains(&"Unblock"));
    // The daemon names them in one of two ways.
    let names = |list: &Value| list["blocked_acis"] == 1 || list["acis"] == json!([ada.id]);
    phone.is_told("blocked", names);
    press(&mut app, ANSWERS, "Unblock");
    answer(&mut app, "Unblock");
    closed(&mut app);
    app.wait_for(COMPOSER);
    // It was sent the list once more, with nobody on it.
    until("the phone to be told of an empty list", || {
        let lists = phone.told("blocked");
        let last = lists.last()?;
        (!names(last)).then_some(())
    });
}
