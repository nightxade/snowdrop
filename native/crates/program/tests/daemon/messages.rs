//! A chat with someone, and what happens around its messages.

use std::thread::sleep;
use std::time::Duration;

use serde_json::json;
use snowdrop_journey::{App, Node};

use crate::common::{ROW, texts};
use crate::steps::{WORDS, all_of, open_chat, open_titled, row_of, send, shows};
use crate::world::World;

const PREVIEW: &str = ".sd-conversation-row .preview";
/// A second delivery would come within this time.
const AGAIN: Duration = Duration::from_millis(1500);

#[test]
fn a_contacts_message_arrives_in_the_sidebar_and_the_chat() {
    let world = World::new();
    let ada = world.contact();
    let mut app = world.open();
    ada.says("hello from ada");
    app.wait_until(PREVIEW, |all| texts(all) == ["hello from ada"]);
    open_chat(&mut app, &ada);
    shows(&mut app, "hello from ada");
}

#[test]
fn a_group_message_arrives_under_the_groups_name_and_our_reply_reaches_the_members() {
    let world = World::new();
    let (ada, bo) = (world.contact(), world.contact());
    let club = world.group("Book club", &ada, &[&bo]);
    let mut app = world.open();
    club.says(&ada, "welcome to the club");
    open_titled(&mut app, "Book club");
    shows(&mut app, "welcome to the club");
    send(&mut app, "glad to be here");
    ada.gets_text("glad to be here");
    bo.gets_text("glad to be here");
}

#[test]
fn a_strangers_message_is_a_message_request() {
    let world = World::new();
    let stranger = world.stranger();
    let mut app = world.open();
    stranger.says("buy my thing");
    row_of(&mut app, &stranger);
    app.wait_until(".sd-conversation-row .", |all| {
        texts(all).contains(&"Message request")
    });
    let all = app.find(".sd-conversation-row .").unwrap();
    assert!(!texts(&all).iter().any(|text| text.contains("buy my thing")));
}

#[test]
fn we_reply_and_the_contact_receives_it() {
    let world = World::new();
    let ada = world.contact();
    let mut app = world.open();
    ada.says("are you there");
    open_chat(&mut app, &ada);
    shows(&mut app, "are you there");
    send(&mut app, "yes, here");
    ada.gets_text("yes, here");
}

#[test]
fn delivery_and_read_receipts_show_on_our_message() {
    let world = World::new();
    let ada = world.contact();
    let mut app = world.open();
    ada.says("hi");
    open_chat(&mut app, &ada);
    send(&mut app, "did you get this");
    let sent = ada.gets_text("did you get this")["timestamp"].clone();
    is_marked(&mut app, "data-status-sent");
    for (receipt, mark) in [
        ("delivery", "data-status-delivered"),
        ("read", "data-status-read"),
    ] {
        ada.does("receipt", json!({ "type": receipt, "timestamps": [sent] }));
        is_marked(&mut app, mark);
    }
}

fn is_marked(app: &mut App<'_>, mark: &str) {
    app.wait_until(
        ".message-header .sd-message-status",
        |all| matches!(all, [one] if one.classes.iter().any(|class| class == mark)),
    );
}

#[test]
fn reactions_to_their_message_and_to_ours_show() {
    let world = World::new();
    let ada = world.contact();
    let mut app = world.open();
    let theirs = ada.says("react to this");
    open_chat(&mut app, &ada);
    shows(&mut app, "react to this");
    let reacts = |emoji: &str, to: serde_json::Value, author: Option<&str>| {
        let reaction = json!({ "emoji": emoji, "target_timestamp": to, "target_author": author });
        ada.does("reacts", reaction);
    };
    reacts("👍", theirs.into(), Some(&ada.id));
    app.wait_until(".reaction-emoji", |all| all.len() == 1);
    send(&mut app, "and to this");
    let ours = ada.gets_text("and to this")["timestamp"].clone();
    reacts("❤️", ours, None);
    // Each has its own: the one below the other.
    let all = app.wait_until(".reaction-emoji", |all| all.len() == 2);
    let ours = shows(&mut app, "and to this");
    assert!(all[0].y < ours.y && ours.y < all[1].y, "{all:?}");
}

#[test]
fn a_typing_indicator_shows_and_goes() {
    let world = World::new();
    let ada = world.contact();
    let mut app = world.open();
    ada.says("one moment");
    open_chat(&mut app, &ada);
    shows(&mut app, "one moment");
    let is_typing = |all: &[Node]| texts(all).iter().any(|text| text.contains("typing"));
    ada.does("typing", json!({ "action": "started" }));
    app.wait_until(".typing-text", is_typing);
    ada.does("typing", json!({ "action": "stopped" }));
    app.wait_until(".typing-text", |all| !is_typing(all));
}

#[test]
fn a_dropped_connection_then_a_new_message_arrives_once() {
    let world = World::new();
    let ada = world.contact();
    let mut app = world.open();
    ada.says("before the drop");
    open_chat(&mut app, &ada);
    shows(&mut app, "before the drop");
    // Shortly after a drop the daemon can send nothing, so that goes first.
    ada.gets("receipt", |_| true);
    world.drop_connection();
    ada.says("after the drop");
    shows(&mut app, "after the drop");
    sleep(AGAIN);
    shows(&mut app, "after the drop");
    shows(&mut app, "before the drop");
}

#[test]
fn messages_queued_before_the_page_connects_show_in_order() {
    let world = World::new();
    let (ada, bo) = (world.contact(), world.contact());
    let said = ["first of three", "second of three", "third of three"];
    for text in said {
        ada.says(text);
    }
    bo.says("hello from bo");
    let mut app = world.open();
    app.wait_until(PREVIEW, |all| {
        texts(all) == ["hello from bo", "third of three"]
    });
    app.wait_until(".sd-conversation-row.data-unread", |all| all.len() == 2);
    open_chat(&mut app, &ada);
    app.wait_until(WORDS, |all| texts(all) == said);
}

#[test]
fn an_evening_in_three_chats_loses_and_repeats_nothing() {
    const ROUNDS: usize = 12;
    let world = World::new();
    let (ada, bo) = (world.contact(), world.contact());
    let club = world.group("Book club", &ada, &[&bo]);
    let mut app = world.open();
    let names = ["ada", "bo", "club"];
    let mut said = [const { Vec::<String>::new() }; 3];
    let open = |app: &mut App<'_>, chat: usize| match chat {
        0 => open_chat(app, &ada),
        1 => open_chat(app, &bo),
        _ => open_titled(app, "Book club"),
    };
    for round in 0..ROUNDS {
        for (chat, name) in names.iter().enumerate() {
            let text = format!("from {name} {round} of evening");
            match chat {
                0 => drop(ada.says(&text)),
                1 => drop(bo.says(&text)),
                _ => club.says(&ada, &text),
            }
            said[chat].push(text);
        }
        // A chat moves up when something arrives: a person waits until the list is at rest.
        app.wait_until(PREVIEW, |all| {
            let all = texts(all);
            let last = said.iter().filter_map(|chat| chat.last());
            last.into_iter()
                .all(|text| all.iter().any(|one| one.contains(text)))
        });
        let here = round % 3;
        open(&mut app, here);
        shows(&mut app, said[here].last().unwrap());
        let ours = format!("to {} {round} of evening", names[here]);
        send(&mut app, &ours);
        said[here].push(ours);
        match round {
            3 => world.drop_connection(),
            6 => {
                world.stop_daemon();
                app.wait_for(".sd-connection-banner");
                for (chat, who) in [&ada, &bo].into_iter().enumerate() {
                    let text = format!("from {} away of evening", names[chat]);
                    who.says(&text);
                    said[chat].push(text);
                }
                world.start_daemon();
                app.wait_until(".sd-connection-banner", <[Node]>::is_empty);
            }
            9 => {
                world.computer.desktop().choose("Quit Snowdrop");
                assert!(app.ended().success());
                app = world.computer.start(&[]);
                crate::common::unlock(&mut app);
                app.wait_until(ROW, |rows| rows.len() == 3);
            }
            _ => {}
        }
    }
    for (chat, said) in said.iter().enumerate() {
        open(&mut app, chat);
        shows(&mut app, said.last().unwrap());
        assert_eq!(
            all_of(&mut app, said.len()),
            *said,
            "in the chat {}",
            names[chat]
        );
    }
    for (who, chats) in [(&ada, [0, 2]), (&bo, [1, 2])] {
        let ours = chats.iter().flat_map(|chat| &said[*chat]);
        for text in ours.filter(|text| text.starts_with("to ")) {
            who.gets_text(text);
            assert_eq!(who.count(text), 1, "{text}");
        }
    }
    app.wait_until(".sd-conversation-row.data-unread", <[Node]>::is_empty);
}
