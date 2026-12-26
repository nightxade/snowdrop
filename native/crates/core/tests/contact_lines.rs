//! The line for a changed profile name.

mod common;

use serde::Deserialize;
use snowdrop_core::services::contact_lines::contact_change_lines;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, Message};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Given {
    previous: Option<Contact>,
    next: Contact,
    conversations: Vec<Conversation>,
    self_id: Option<ContactId>,
    now: Millis,
}

#[test]
fn the_lines_are_the_old_apps() {
    common::replay("contact_change_lines", |it: &Given| -> Vec<Message> {
        contact_change_lines(
            it.previous.as_ref(),
            &it.next,
            &it.conversations,
            it.self_id.as_ref(),
            it.now,
        )
    });
}

fn ana(profile: &str, name: &str, version: Option<i64>) -> Contact {
    Contact {
        id: "ana".into(),
        name: name.into(),
        profile_name: Some(profile.into()),
        avatar_version: version,
        ..Contact::default()
    }
}

fn texts(previous: Option<&Contact>, next: &Contact) -> Vec<String> {
    let chats = [Conversation {
        member_ids: vec!["me".into(), "ana".into()],
        ..common::group("g1")
    }];
    let lines = contact_change_lines(previous, next, &chats, Some(&"me".into()), 7);
    lines.iter().filter_map(|m| m.system_text.clone()).collect()
}

#[test]
fn only_a_change_from_a_held_name_to_another_makes_a_line() {
    let a = ana("Ana A", "Ana A", None);
    let b = ana("Ana B", "Ana B", Some(5));
    assert_eq!(texts(None, &a), [""; 0], "first learned");
    assert_eq!(
        texts(Some(&a), &b),
        ["Ana A changed their profile name to Ana B."]
    );
    let stale = ana("Ana A", "Ana A", Some(2));
    assert_eq!(texts(Some(&b), &stale), [""; 0], "an older listing");
    assert_eq!(
        texts(
            Some(&ana("Ana A", "Annie", None)),
            &ana("Ana B", "Annie", Some(9))
        ),
        ["Annie changed their profile name from Ana A to Ana B."]
    );
}

#[test]
fn spacing_and_composition_are_no_change_and_the_same_change_is_the_same_line() {
    let held = ana("Zo\u{eb}  Park", "Zo\u{eb} Park", None);
    for next in [" Zoe\u{308} Park ", "Zo\u{eb}\tPark"] {
        assert_eq!(texts(Some(&held), &ana(next, "x", Some(3))), [""; 0]);
    }
    let chats = [common::direct("ana")];
    let id = |now| {
        let (a, b) = (ana("A", "A", None), ana("B", "B", None));
        contact_change_lines(Some(&a), &b, &chats, None, now)[0]
            .id
            .clone()
    };
    assert_eq!(id(1), id(2));
}
