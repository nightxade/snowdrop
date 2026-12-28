//! Making a group, and what its members and admins change, on the demo account, with real keys
//! and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, first_space, nth, open, picture, tab_to, texts};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const TITLE: &str = ".modal-header .title";
const FIELD: &str = ".modal .input";
const PERSON: &str = ".modal .people-row";
const CHIP: &str = ".modal .chip";
const MAIN: &str = ".modal-footer .button.primary";
const CHAT: &str = ".chat-title-text";

fn key(app: &App<'_>, key: impl Into<Key>) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

fn press(app: &mut App<'_>, node: &Node) {
    app.click_on(node, Button::Left).unwrap();
}

fn titled(app: &mut App<'_>, title: &str) {
    app.wait_until(TITLE, |titles| texts(titles) == [title]);
}

fn closed(app: &mut App<'_>) {
    app.wait_until(".modal", <[Node]>::is_empty);
}

fn focused(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| node.focused)
}

fn checked(node: &Node) -> bool {
    node.classes.iter().any(|class| class == "data-checked")
}

/// What says `label` in one of these buttons, once it does.
fn labelled(app: &mut App<'_>, selector: &str, label: &str) -> Node {
    let says = |node: &Node| node.text.as_deref() == Some(label);
    let all = app.wait_until(&format!("{selector} ."), |all| all.iter().any(says));
    all.into_iter().find(says).unwrap()
}

/// The group the user runs with someone else.
fn engineering(display: &Display) -> App<'_> {
    in_engineering(demo(display))
}

fn in_engineering(mut app: App<'_>) -> App<'_> {
    first_space(&mut app);
    open(&mut app, "Orchard · Engineering");
    app
}

/// Opens a dialog from what there is about the open group.
fn about(app: &mut App<'_>, label: &str) {
    app.click(".chat-title").unwrap();
    let button = labelled(app, ".about-chat .button", label);
    press(app, &button);
}

/// Makes a group with two others, and is in it then.
fn make(app: &mut App<'_>, name: &str) {
    app.display.key('n', Modifiers::CTRL).unwrap();
    app.wait_until(".palette-input", focused);
    // The first line.
    key(app, Key::ENTER);
    titled(app, "New group");
    app.wait_until(FIELD, focused);
    labelled(app, MAIN, "Next without members");
    for (at, who) in ["lucia", "annika"].into_iter().enumerate() {
        app.display.type_text(who).unwrap();
        let found = app.wait_until(PERSON, |all| all.len() == 1);
        press(app, &found[0]);
        app.wait_until(CHIP, |chips| chips.len() == at + 1);
        app.click(FIELD).unwrap();
        // That clears the search.
        key(app, Key::ESCAPE);
        app.wait_until(PERSON, |all| all.len() > 3);
    }
    picture(app, "new-group.png");
    let next = labelled(app, MAIN, "Next");
    press(app, &next);
    titled(app, "Name this group");
    app.wait_until(FIELD, focused);
    app.display.type_text(name).unwrap();
    app.wait_until(MAIN, nth(0, |one| one.enabled));
}

#[test]
fn a_group_is_made_and_left_to_someone_else() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    make(&mut app, "Night walks with everyone");
    // There is little room left, and a photo to add.
    app.wait_until(".modal .counter", |left| texts(left) == ["7"]);
    app.click(".group-photo .button").unwrap();
    labelled(&mut app, ".group-photo .button", "Change photo");
    picture(&mut app, "new-group-name.png");
    app.click(FIELD).unwrap();
    app.wait_until(FIELD, focused);
    key(&app, Key::ENTER);
    closed(&mut app);
    let name = "Night walks with everyone";
    app.wait_until(CHAT, |title| texts(title) == [name]);
    // To write in it.
    app.wait_until(".composer-text", focused);

    about(&mut app, "Leave group");
    titled(&mut app, "Leave “Night walks with everyone”?");
    // Someone has to take over first.
    let leave = labelled(&mut app, ".modal-footer .button.danger", "Leave group");
    assert!(!leave.enabled);
    let people = app.wait_until(PERSON, |all| all.len() == 2);
    picture(&mut app, "leave-group.png");
    press(&mut app, &people[0]);
    let leave = app.wait_until(".modal-footer .button.danger", nth(0, |one| one.enabled));
    press(&mut app, &leave[0]);
    closed(&mut app);
    app.wait_until(".composer-text", <[Node]>::is_empty);
}

#[test]
fn people_are_ticked_with_the_keyboard() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = engineering(&display);
    about(&mut app, "Add members");
    titled(&mut app, "Add members");
    app.wait_until(FIELD, focused);
    let people = app.wait_until(PERSON, |all| all.len() > 5);
    assert!(people.iter().any(|one| checked(one) && !one.enabled));
    picture(&mut app, "add-members.png");
    let add = app.find(MAIN).unwrap();
    assert!(!add[0].enabled);
    tab_to(&mut app, PERSON, focused);
    key(&app, ' ');
    // It is still on that row.
    app.wait_until(PERSON, |all| {
        all.iter().any(|one| one.focused && checked(one))
    });
    key(&app, Key::TAB);
    app.wait_until(PERSON, |all| {
        all.iter().any(|one| one.focused && !checked(one))
    });
    key(&app, ' ');
    app.wait_until(CHIP, |chips| chips.len() == 2);
    let add = labelled(&mut app, MAIN, "Add 2 members");
    let before = app.find(".members .member").unwrap().len();
    press(&mut app, &add);
    closed(&mut app);
    app.wait_until(".members .member", |all| all.len() == before + 2);
}

#[test]
fn a_group_gets_another_name_and_description() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = engineering(&display);
    about(&mut app, "Edit group");
    titled(&mut app, "Edit group");
    app.wait_until(FIELD, focused);
    // Nothing is different yet.
    assert!(!app.find(MAIN).unwrap()[0].enabled);
    display.key('a', Modifiers::CTRL).unwrap();
    display.type_text("Orchard Builders").unwrap();
    app.wait_until(MAIN, nth(0, |one| one.enabled));
    app.click(".group-about").unwrap();
    app.wait_until(".group-about .area-text", focused);
    display.type_text("We build. ").unwrap();
    picture(&mut app, "edit-group.png");
    app.click(MAIN).unwrap();
    closed(&mut app);
    app.wait_until(CHAT, |title| texts(title) == ["Orchard Builders"]);
}

#[test]
fn the_link_is_shown_changed_and_replaced() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = engineering(&display);
    about(&mut app, "Group link");
    titled(&mut app, "Group link");
    app.wait_until(".modal .switch-row", |all| focused(all) && checked(&all[0]));
    let link = ".modal .link-text";
    let before = app.wait_for(link).text;
    app.wait_until(".modal .qr", |code| code.len() == 1);
    picture(&mut app, "group-link.png");
    let approval = labelled(&mut app, ".modal .button", "An admin approves them");
    press(&mut app, &approval);
    app.wait_until(".link-modes .button.primary .", |on| {
        texts(on) == ["An admin approves them"]
    });
    let reset = app.wait_until(".group-link .button.small", |all| all.len() == 4);
    press(&mut app, &reset[3]);
    titled(&mut app, "Reset the group link?");
    app.wait_until(".modal-footer .button.ghost", focused);
    picture(&mut app, "reset-link.png");
    // Only one step back.
    key(&app, Key::ESCAPE);
    titled(&mut app, "Group link");
    let reset = app.wait_until(".group-link .button.small", nth(3, |one| one.focused));
    press(&mut app, &reset[3]);
    let confirm = labelled(&mut app, ".modal-footer .button.danger", "Reset link");
    press(&mut app, &confirm);
    titled(&mut app, "Group link");
    app.wait_until(link, nth(0, |one| one.text != before));
    // Off, there is none.
    app.click(".modal .switch-row").unwrap();
    app.wait_until(link, <[Node]>::is_empty);
    app.wait_until(".modal .switch-row", |all| {
        focused(all) && !checked(&all[0])
    });
    key(&app, Key::ESCAPE);
    closed(&mut app);
}

#[test]
fn who_may_write_is_changed() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = engineering(&display);
    about(&mut app, "Permissions");
    titled(&mut app, "Permissions");
    let rules = app.wait_until(".modal .select", |all| all.len() == 3);
    picture(&mut app, "permissions.png");
    press(&mut app, &rules[2]);
    // Those that are chosen, and the two there are for this one.
    let words = ".select .";
    app.wait_until(words, |all| texts(all).contains(&"Only admins"));
    picture(&mut app, "permissions-open.png");
    key(&app, Key::DOWN);
    key(&app, Key::ENTER);
    let chosen = ["All members", "All members", "Only admins"];
    app.wait_until(".modal .select .", |all| texts(all) == chosen);
    app.wait_until(".modal .select.data-busy", <[Node]>::is_empty);
    app.click(MAIN).unwrap();
    closed(&mut app);
    // Signal has it, and not only the dialog.
    about(&mut app, "Permissions");
    app.wait_until(".modal .select .", |all| texts(all) == chosen);
}

#[test]
fn a_request_is_answered_and_the_keyboard_goes_to_the_next() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = engineering(&display);
    let answers = ".members .pending .icon-button";
    // Two who ask, each to be let in or not, and one who is invited.
    let all = app.wait_until(answers, |all| all.len() == 5);
    press(&mut app, &all[0]);
    let approve = labelled(&mut app, MAIN, "Approve request");
    app.wait_until(MAIN, focused);
    picture(&mut app, "approve.png");
    press(&mut app, &approve);
    closed(&mut app);
    app.wait_until(answers, |all| all.len() == 3 && all[0].focused);
    // Turned away: the invite is next.
    let deny = app.find(answers).unwrap();
    press(&mut app, &deny[1]);
    // The careful choice has the keyboard.
    app.wait_until(".modal-footer .button.ghost", focused);
    let deny = labelled(&mut app, ".modal-footer .button.danger", "Deny request");
    press(&mut app, &deny);
    closed(&mut app);
    app.wait_until(answers, |all| all.len() == 1 && all[0].focused);
    key(&app, Key::ENTER);
    let revoke = labelled(&mut app, ".modal-footer .button.danger", "Revoke invite");
    press(&mut app, &revoke);
    closed(&mut app);
    // Nobody waits any more, so it goes to the members.
    app.wait_until(".members .member", focused);
}

#[test]
fn a_dialog_goes_when_its_user_is_no_longer_an_admin() {
    for dialog in ["Permissions", "Edit group"] {
        let display = Display::start(1200, 800).unwrap();
        let mut app = engineering(&display);
        app.happens(&json!({"what": "admins_edit", "chat": "orchard-eng"}));
        about(&mut app, dialog);
        titled(&mut app, dialog);
        let no_admin =
            json!({"what": "admin", "chat": "orchard-eng", "who": "me", "is_admin": false});
        app.happens(&no_admin);
        closed(&mut app);
        app.wait_until(".toast .title", |said| {
            texts(said) == ["You can no longer change this group."]
        });
        common::focus_is_somewhere(&mut app);
    }
}
