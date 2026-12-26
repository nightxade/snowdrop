//! The account listing kept for a start that cannot reach signal-cli.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::rc::Rc;

use serde::Deserialize;
use snowdrop_core::records::{MemoryRecords, Records};
use snowdrop_core::services::Stores;
use snowdrop_core::services::account_snapshot::{AccountSnapshot, MAX_SNAPSHOT_CHARS};
use snowdrop_core::testing::contact;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;

const KEY: &str = "snowdrop.accountSnapshot:demo";

fn snapshot(stores: &Stores, records: &Rc<MemoryRecords>) -> AccountSnapshot {
    let records = Rc::clone(records) as Rc<dyn Records>;
    AccountSnapshot::new(stores, records, || "demo".into())
}

fn fill(stores: &Stores, me: Contact, contacts: &[Contact], chats: &[Conversation]) {
    stores.session.update(|s| {
        s.me = Some(me);
        s.mark_synced();
    });
    stores
        .contacts
        .update(|c| c.upsert_many(contacts.iter().cloned()));
    stores
        .conversations
        .update(|c| c.upsert_many(chats.iter().cloned()));
}

fn person(id: &str) -> Contact {
    Contact {
        number: Some("+15550100".into()),
        avatar_url: Some("data:image/png;base64,AAAA".into()),
        ..contact(id)
    }
}

#[test]
fn what_was_saved_comes_back_without_the_pictures() {
    let records = Rc::new(MemoryRecords::default());
    let stores = Stores::default();
    let chat = Conversation {
        avatar_url: Some("data:image/png;base64,AAAA".into()),
        ..common::group("g1")
    };
    fill(&stores, person("me"), &[person("ana")], &[chat]);
    snapshot(&stores, &records).save();
    assert!(!records.get(KEY).unwrap().contains("base64"));

    let later = Stores::default();
    assert!(snapshot(&later, &records).restore());
    assert_eq!(later.session.get().me.as_ref().unwrap().id.as_str(), "me");
    assert!(later.contacts.get().get(&"ana".into()).is_some());
    assert_eq!(later.conversations.get().all().count(), 1);
}

#[test]
fn nothing_is_saved_before_the_listing_is_here_or_past_the_limit() {
    let records = Rc::new(MemoryRecords::default());
    let stores = Stores::default();
    stores.session.update(|s| s.me = Some(person("me")));
    snapshot(&stores, &records).save();
    assert_eq!(records.get(KEY), None);

    let huge = Contact {
        name: "n".repeat(MAX_SNAPSHOT_CHARS),
        ..contact("ana")
    };
    fill(&stores, person("me"), &[huge], &[]);
    snapshot(&stores, &records).save();
    assert_eq!(records.get(KEY), None);
    // Over a record already there, the last saved chats stay.
    records.set(KEY, "earlier").unwrap();
    snapshot(&stores, &records).save();
    assert_eq!(records.get(KEY).as_deref(), Some("earlier"));
}

#[test]
fn a_damaged_record_restores_nothing() {
    let damaged = [
        "nonsense",
        "[]",
        "null",
        r#"{"contacts":[],"conversations":[]}"#,
        r#"{"self":{"id":"me","name":"Me","color":"x"},"contacts":{},"conversations":[]}"#,
        r#"{"self":{"id":"me","name":"Me","color":"x"},"contacts":[]}"#,
    ];
    for record in damaged {
        let records = Rc::new(MemoryRecords::default());
        records.set(KEY, record).unwrap();
        let stores = Stores::default();
        assert!(!snapshot(&stores, &records).restore(), "{record}");
        assert!(stores.session.get().me.is_none());
    }
}

#[derive(Debug, Deserialize)]
struct Given {
    #[serde(rename = "self")]
    me: Contact,
    contacts: Vec<Contact>,
    conversations: Vec<Conversation>,
}

#[test]
fn the_record_is_the_old_apps() {
    common::replay(
        "account_snapshot",
        |given: &Given| -> Option<serde_json::Value> {
            let records = Rc::new(MemoryRecords::default());
            let stores = Stores::default();
            fill(
                &stores,
                given.me.clone(),
                &given.contacts,
                &given.conversations,
            );
            snapshot(&stores, &records).save();
            records.get(KEY).and_then(|s| serde_json::from_str(&s).ok())
        },
    );
}
