//! Dialogs: where the keyboard goes when they close or change, and what they do while the world
//! behind them goes on.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::time::Duration;

use common::{
    CHAT, COMPOSER, CURRENT, WORDS, a_while, closed, demo, ends_with, fill, first_space,
    focus_is_somewhere, focused, has_focus, item, keeps_focus, key, open, press, row, texts,
    titled, with_ctrl,
};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const DIALOG: &str = ".modal";
const PALETTE: &str = ".palette-input";
const ACTIONS: &str = ".note-action";

/// Runs a command by its name.
fn command(app: &mut App<'_>, name: &str) {
    with_ctrl(app, 'k');
    has_focus(app, PALETTE);
    app.display.type_text(&format!(">{name}")).unwrap();
    app.wait_until(".palette-item .title", |all| {
        texts(all)
            .first()
            .is_some_and(|title| title.eq_ignore_ascii_case(name))
    });
    key(app, Key::ENTER);
}

/// Stands on the newest message of Priya's chat, which says that.
fn on_a_message(app: &mut App<'_>, text: &str) {
    open(app, "Priya Castellan");
    app.happens(&json!({"what": "message", "chat": "dm-priya", "text": text}));
    app.wait_until(WORDS, ends_with(text));
    app.click(COMPOSER).unwrap();
    key(app, Key::ESCAPE);
    has_focus(app, CURRENT);
}

fn send_to_annika(app: &mut App<'_>, text: &str) {
    open(app, "Annika Moreau");
    app.click(COMPOSER).unwrap();
    app.display.type_text(text).unwrap();
    key(app, Key::ENTER);
    // The mark that it is on its way follows the text.
    app.wait_until(WORDS, |all| {
        texts(all).last().is_some_and(|last| last.starts_with(text))
    });
}

#[test]
fn a_dialog_gives_the_focus_back_to_what_opened_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let buttons = app.find(".sd-sidebar .icon-button").unwrap();
    // New message, and the new group it can lead to.
    let write = buttons
        .iter()
        .filter(|b| b.y < 130.0)
        .max_by(|a, b| a.x.total_cmp(&b.x));
    app.click_on(write.unwrap(), Button::Left).unwrap();
    has_focus(&mut app, PALETTE);
    key(&app, Key::ENTER);
    titled(&mut app, "New group");
    key(&app, Key::ESCAPE);
    closed(&mut app);
    keeps_focus(&mut app, ".sd-sidebar .icon-button");

    on_a_message(&mut app, "from here");
    // A command that opens a dialog of its own.
    command(&mut app, "open settings");
    app.wait_for(".settings");
    // Nor do the shortcuts of the app act behind it.
    display.key(Key::DOWN, Modifiers::ALT).unwrap();
    a_while(&mut app);
    key(&app, Key::ESCAPE);
    app.wait_until(".settings", <[Node]>::is_empty);
    assert_eq!(texts(&app.find(CHAT).unwrap()), ["Priya Castellan"]);
    keeps_focus(&mut app, CURRENT);
    // One from the menu of the message.
    with_ctrl(&app, Key::ENTER);
    let delete = item(&mut app, "Delete for me");
    app.click_on(&delete, Button::Left).unwrap();
    app.wait_for(DIALOG);
    key(&app, Key::ESCAPE);
    closed(&mut app);
    keeps_focus(&mut app, CURRENT);
}

#[test]
fn a_menu_goes_when_a_shortcut_is_pressed_over_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    app.click(COMPOSER).unwrap();
    common::tab_to(&mut app, ".composer-more", focused);
    key(&app, Key::ENTER);
    app.wait_for(".menu-list");
    with_ctrl(&app, 'k');
    has_focus(&mut app, PALETTE);
    key(&app, Key::ESCAPE);
    closed(&mut app);
    keeps_focus(&mut app, ".composer-more");
    assert!(app.find(".menu-list").unwrap().is_empty());
    key(&app, Key::ENTER);
    app.wait_for(".menu-list");
    with_ctrl(&app, 'f');
    app.wait_until(".menu-list", <[Node]>::is_empty);
    keeps_focus(&mut app, ".chat-search .input");
}

#[test]
fn a_changed_number_is_asked_about_unless_the_user_writes_on() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    app.happens(&json!({"what": "slow", "call": "send", "ms": 900}));
    send_to_annika(&mut app, "hello");
    app.pass(Duration::from_millis(100));
    display.type_text("and more").unwrap();
    app.wait_until(ACTIONS, |all| texts(all).contains(&"Review safety number"));
    a_while(&mut app);
    assert_eq!(app.find(DIALOG).unwrap(), []);
    let field = app.wait_for(COMPOSER);
    assert!(field.focused && field.text.as_deref() == Some("and more"));
    // Somebody who waits for it sees it at once.
    key(&app, Key::ENTER);
    titled(&mut app, "Safety Number Changes");
    key(&app, Key::ESCAPE);
    closed(&mut app);
}

#[test]
fn a_message_can_not_be_sent_again_to_someone_blocked() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    send_to_annika(&mut app, "hello");
    titled(&mut app, "Safety Number Changes");
    key(&app, Key::ESCAPE);
    closed(&mut app);
    let all = ["Review safety number", "Retry", "Delete"];
    app.wait_until(ACTIONS, |shown| texts(shown) == all);
    app.happens(&json!({"what": "answered", "chat": "dm-annika", "answer": "block"}));
    app.wait_until(ACTIONS, |shown| texts(shown) == ["Delete"]);
    app.happens(&json!({"what": "answered", "chat": "dm-annika", "answer": "unblock"}));
    app.wait_until(ACTIONS, |shown| texts(shown) == all);
}

#[test]
fn an_answered_request_does_not_call_the_user_back() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    app.happens(&json!({"what": "slow", "call": "answer", "ms": 700}));
    open(&mut app, "Marlowe Quist");
    press(&mut app, ".request-actions .button", "Accept");
    open(&mut app, "Priya Castellan");
    app.wait_until(".sd-conversation-row .preview", |all| {
        texts(all)
            .iter()
            .filter(|text| **text == "Message request")
            .count()
            == 1
    });
    a_while(&mut app);
    assert!(!app.wait_for(COMPOSER).focused);
}

#[test]
fn a_group_made_from_within_a_space_is_opened_in_home() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    first_space(&mut app);
    command(&mut app, "new message");
    app.wait_until(".palette-item .title", |all| {
        texts(all).first() == Some(&"New group")
    });
    key(&app, Key::ENTER);
    titled(&mut app, "New group");
    press(&mut app, ".modal-footer .button", "Next without members");
    titled(&mut app, "Name this group");
    has_focus(&mut app, ".modal .input");
    display.type_text("Weekend plans").unwrap();
    // The first try does not get through, and the user can try again from where they are.
    app.happens(&json!({"what": "fails"}));
    key(&app, Key::ENTER);
    app.wait_until(".modal .", |all| {
        texts(all)
            .iter()
            .any(|text| text.contains("Check your connection"))
    });
    keeps_focus(&mut app, ".modal .");
    key(&app, Key::ENTER);
    closed(&mut app);
    app.wait_until(".space-name", <[Node]>::is_empty);
    app.wait_until(CHAT, |all| texts(all) == ["Weekend plans"]);
    app.wait_until(common::OPEN_ROW, |all| texts(all) == ["Weekend plans"]);
}

#[test]
fn a_dialog_stays_when_its_message_is_far_away() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    on_a_message(&mut app, "look at me");
    with_ctrl(&app, Key::ENTER);
    let details = item(&mut app, "Message details");
    app.click_on(&details, Button::Left).unwrap();
    titled(&mut app, "Message details");
    let labels = app.wait_until(".modal .fact-label", |labels| labels.len() > 1);
    assert_eq!(texts(&labels)[..2], ["Sent", "Received"]);
    fill(&mut app, "dm-priya", 90);
    app.wait_until(WORDS, |all| !texts(all).contains(&"look at me"));
    a_while(&mut app);
    titled(&mut app, "Message details");
    key(&app, Key::ESCAPE);
    closed(&mut app);
    focus_is_somewhere(&mut app);
}

#[test]
fn a_quick_hand_does_not_close_the_dialog_it_opened() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    on_a_message(&mut app, "details of me");
    let words = app.find(WORDS).unwrap().pop().unwrap();
    app.click_on(&words, Button::Right).unwrap();
    let details = item(&mut app, "Message details");
    app.click_on(&details, Button::Left).unwrap();
    app.click_at(details.middle(), Button::Left).unwrap();
    titled(&mut app, "Message details");
    a_while(&mut app);
    titled(&mut app, "Message details");
}

#[test]
fn marking_a_number_from_a_group_leaves_that_chat_unread() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    app.happens(&json!({"what": "message", "chat": "dm-mum", "text": "waiting", "count": 3}));
    let unread = |app: &mut App<'_>| {
        let mum = row(app, "Rosalind Hale");
        mum.classes.iter().any(|class| class == "data-unread")
    };
    app.wait_until(".sd-conversation-row .preview", |all| {
        texts(all).iter().any(|text| text.starts_with("waiting"))
    });
    assert!(unread(&mut app));
    open(&mut app, "Allotment Plot 14");
    let names = app.wait_until(".members .member-name", |all| all.len() > 3);
    let mum = names
        .iter()
        .find(|n| n.text.as_deref() == Some("Rosalind Hale"));
    app.click_on(mum.unwrap(), Button::Right).unwrap();
    let look = item(&mut app, "View safety number");
    app.click_on(&look, Button::Left).unwrap();
    titled(&mut app, "Verify Safety Number");
    has_focus(&mut app, ".safety-card .button");
    key(&app, Key::ENTER);
    app.wait_until(".safety-card .hint", |all| texts(all) == ["Verified"]);
    key(&app, Key::ESCAPE);
    closed(&mut app);
    a_while(&mut app);
    assert!(unread(&mut app));
}

#[test]
fn the_card_of_a_member_has_the_focus_from_the_menu_too() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Allotment Plot 14");
    let members = app.wait_until(".members .member", |all| all.len() > 3);
    app.click_on(&members[1], Button::Right).unwrap();
    let profile = item(&mut app, "Profile");
    app.click_on(&profile, Button::Left).unwrap();
    app.wait_for(".profile");
    keeps_focus(&mut app, ".profile .");
}

#[test]
fn a_group_is_not_left_by_accident() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Allotment Plot 14");
    app.click(".chat-title").unwrap();
    press(&mut app, ".about-chat .button", "Leave group");
    // That is "Cancel".
    has_focus(&mut app, ".modal-footer .button.ghost");
    key(&app, Key::ENTER);
    closed(&mut app);
    app.wait_for(COMPOSER);
}

#[test]
fn a_chat_that_is_left_can_still_be_taken_out_of_a_forward() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    on_a_message(&mut app, "forward me");
    let words = app.find(WORDS).unwrap().pop().unwrap();
    app.click_on(&words, Button::Right).unwrap();
    let forward = item(&mut app, "Forward");
    app.click_on(&forward, Button::Left).unwrap();
    has_focus(&mut app, PALETTE);
    // A chat is picked with the pointer, and the user types on.
    let rows = app.wait_until(".palette-item", |rows| rows.len() > 2);
    app.click_on(&rows[1], Button::Left).unwrap();
    app.wait_until(".palette-item.data-checked", |all| all.len() == 1);
    display.type_text("allotment").unwrap();
    app.wait_until(".palette-item .title", |all| {
        texts(all) == ["Allotment Plot 14"]
    });
    key(&app, Key::ENTER);
    let names = ".forward-names";
    app.wait_until(names, |all| texts(all)[0].contains("Allotment Plot 14"));
    app.happens(&json!({"what": "left", "chat": "allotment"}));
    a_while(&mut app);
    key(&app, Key::ENTER);
    app.wait_until(names, |all| !texts(all)[0].contains("Allotment Plot 14"));
}

#[test]
fn a_message_and_a_picture_stay_when_the_window_gets_narrow() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    on_a_message(&mut app, "still here");
    display.resize(800, 800).unwrap();
    display.resize(600, 800).unwrap();
    app.wait_for(".sd-navigation-toggle");
    keeps_focus(&mut app, CURRENT);
    let shared = json!({"what": "message", "chat": "dm-priya", "text": "", "picture": "plain"});
    app.happens(&shared);
    let tile = app.wait_until(".media-tile.data-state-ready", |all| !all.is_empty());
    app.click_on(tile.last().unwrap(), Button::Left).unwrap();
    app.wait_for(".viewer");
    display.resize(500, 800).unwrap();
    a_while(&mut app);
    app.wait_for(".viewer");
}

#[test]
fn a_long_word_stays_in_the_search_of_all_chats() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = common::demo_with(&display, &["tui"]);
    display
        .key('F', Modifiers::CTRL | Modifiers::SHIFT)
        .unwrap();
    has_focus(&mut app, PALETTE);
    let long = format!("https://example.test/{}", "a".repeat(130));
    display.type_text(&long).unwrap();
    app.wait_until(".modal .", |all| {
        texts(all)
            .iter()
            .any(|text| text.starts_with("No results for"))
    });
    let dialog = app.wait_for(DIALOG);
    let parts = app.find(".modal .").unwrap();
    for part in parts.iter().filter(|part| part.kind == "GtkLabel") {
        assert!(
            part.x + part.width <= dialog.x + dialog.width + 1.0,
            "{part:?}"
        );
    }
}

fn engineering(display: &Display) -> App<'_> {
    let mut app = demo(display);
    first_space(&mut app);
    open(&mut app, "Orchard · Engineering");
    app
}

fn about(app: &mut App<'_>, label: &str) {
    app.click(".chat-title").unwrap();
    press(app, ".about-chat .button", label);
}

#[test]
fn a_group_is_not_edited_without_the_connection() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = engineering(&display);
    about(&mut app, "Edit group");
    titled(&mut app, "Edit group");
    has_focus(&mut app, ".modal .input");
    display.type_text("Better ").unwrap();
    app.happens(&json!({"what": "gone"}));
    key(&app, Key::ENTER);
    app.wait_until(".modal .", |all| {
        texts(all)
            .iter()
            .any(|text| text.contains("Check your connection"))
    });
    keeps_focus(&mut app, ".modal .");
}

/// It is written in the colour of danger.
fn is_red(app: &mut App<'_>, selector: &str, label: &str) {
    let is_it = |node: &Node| node.text.as_deref() == Some(label);
    let all = app.wait_until(selector, |all| all.iter().any(is_it));
    let (x, y) = all.into_iter().find(is_it).unwrap().middle();
    let mut along = (-20..20).map(|by| app.colour((x + f64::from(by), y)).unwrap());
    assert!(
        along.any(|colour| colour.0 > 170 && colour.1 < 130 && colour.2 < 130),
        "{label} is not red"
    );
}

#[test]
fn a_question_over_two_sheets_leaves_the_focus_in_the_one_on_top() {
    let display = Display::start(600, 800).unwrap();
    let mut app = demo(&display);
    app.wait_until(".sheet-layer .sd-rail", |rail| {
        rail.iter().any(|r| r.x >= 0.0)
    });
    let chat = row(&mut app, "Allotment Plot 14");
    app.click_on(&chat, Button::Left).unwrap();
    app.wait_until(".sheet-layer .sd-rail", <[Node]>::is_empty);
    app.click(".sd-navigation-toggle").unwrap();
    app.wait_for(".sheet-layer .sd-rail");
    display
        .key('M', Modifiers::CTRL | Modifiers::SHIFT)
        .unwrap();
    // The sheet has slid in.
    app.wait_until(".sheet-layer .sd-members", |all| {
        all.len() == 1 && all[0].x + all[0].width <= 616.0
    });
    let members = app.wait_until(".sheet-layer .members .member", |all| all.len() > 3);
    app.click_on(&members[0], Button::Left).unwrap();
    app.wait_for(".profile");
    is_red(&mut app, ".profile .button .", "Block");
    press(&mut app, ".profile .button", "Block");
    app.wait_for(DIALOG);
    key(&app, Key::ESCAPE);
    closed(&mut app);
    keeps_focus(&mut app, ".sheet-layer .sd-members .");
}

#[test]
fn what_plays_is_closed_by_key() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = common::demo_with(&display, &["voice"]);
    open(&mut app, "Rafferty Obi");
    let notes = app.wait_until(".voice-toggle", |all| all.len() == 3);
    app.click_on(&notes[1], Button::Left).unwrap();
    app.wait_for(".now-playing");
    // It plays on over another chat, where its message is not.
    open(&mut app, "Priya Castellan");
    common::tab_to(&mut app, ".playing-close", focused);
    key(&app, Key::ENTER);
    app.wait_until(".now-playing", <[Node]>::is_empty);
    keeps_focus(&mut app, ".message-row");
}

#[test]
fn someone_let_in_on_the_phone_leaves_the_focus_to_the_next() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = engineering(&display);
    let answers = ".members .pending .icon-button";
    // Two who ask, each to be let in or not, and one who is invited.
    app.wait_until(answers, |all| all.len() == 5);
    common::tab_to(&mut app, answers, |all| all[0].focused);
    app.happens(&json!({"what": "added", "chat": "orchard-eng", "who": "sunniva"}));
    app.wait_until(answers, |all| all.len() == 3 && all[0].focused);
    app.happens(&json!({"what": "added", "chat": "orchard-eng", "who": "wren"}));
    app.happens(&json!({"what": "added", "chat": "orchard-eng", "who": "emeka"}));
    app.wait_until(answers, <[Node]>::is_empty);
    keeps_focus(&mut app, ".members .");

    about(&mut app, "Add members");
    titled(&mut app, "Add members");
    display.type_text("hana").unwrap();
    app.wait_until(".modal .people-row", |all| all.len() == 1);
    common::tab_to(&mut app, ".modal .people-row", focused);
    app.happens(&json!({"what": "added", "chat": "orchard-eng", "who": "hana"}));
    app.wait_until(".modal .people-row .", |all| {
        texts(all).contains(&"In this group")
    });
    keeps_focus(&mut app, ".modal .");
}

#[test]
fn a_long_name_of_ones_own_stays_in_the_card() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let name = "WMWMWMWMWMWMWMWMWMWMWMWMWM";
    app.happens(&json!({"what": "profile_renamed", "who": "mum", "name": name}));
    open(&mut app, "Allotment Plot 14");
    let names = app.wait_until(".members .member-name", |all| all.len() > 3);
    let mum = names
        .iter()
        .find(|n| n.text.as_deref() == Some("Rosalind Hale"));
    app.click_on(mum.unwrap(), Button::Left).unwrap();
    let card = app.wait_for(".profile");
    let own = app.wait_for(".profile-own-name");
    assert_eq!(own.text.as_deref(), Some(name));
    assert!(own.x >= card.x && own.x + own.width <= card.x + card.width);
    // On more than one line: the card is as wide as any.
    assert!(
        own.height > 24.0 && (card.width - 288.0).abs() < 2.0,
        "{own:?} {card:?}"
    );
    common::picture(&mut app, "long-name.png");
}

#[test]
fn a_menu_is_used_with_the_button_held_down() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    on_a_message(&mut app, "held");
    app.hover(CURRENT).unwrap();
    display.press(Button::Right).unwrap();
    let details = item(&mut app, "Message details");
    app.hover_on(&details).unwrap();
    display.release(Button::Right).unwrap();
    titled(&mut app, "Message details");
    app.click_at(details.middle(), Button::Left).unwrap();
    a_while(&mut app);
    titled(&mut app, "Message details");
    // Later a click beside it is meant.
    display.click(40, 780, Button::Left).unwrap();
    closed(&mut app);
}
