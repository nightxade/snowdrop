//! What the user deleted is remembered, within bounds, so that nothing brings it back.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::rc::Rc;

use serde::Deserialize;
use serde_json::Value;
use snowdrop_core::records::{MemoryRecords, Records};
use snowdrop_core::services::deleted_messages::{
    DELETED_MESSAGES_KEY_PREFIX, DeletedMessages, MAX_CHAT_TOMBSTONES, MAX_DELETED_MESSAGES,
    MAX_EXPIRED_MESSAGES,
};
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ConversationId, Message, MessageId};

/// 2100, far past any clock here.
const FAR: Millis = 4_102_444_800_000;
const DAY: Millis = 24 * 60 * 60 * 1000;

fn key() -> String {
    format!("{DELETED_MESSAGES_KEY_PREFIX}:demo")
}

fn ana() -> ConversationId {
    ConversationId::direct(&"ana".into())
}

fn other() -> ConversationId {
    ConversationId::group("other")
}

fn id(author: &str, sent_at: Millis) -> MessageId {
    MessageId::new(&author.into(), sent_at)
}

fn ids(author: &str, count: usize) -> Vec<MessageId> {
    (1..=count)
        .map(|n| id(author, i64::try_from(n).unwrap()))
        .collect()
}

fn message(author: &str, sent_at: Millis) -> Message {
    Message::new(ana(), author.into(), sent_at)
}

/// One disk, opened as often as a test likes, at whatever time it likes.
#[derive(Default)]
struct Disk(Rc<MemoryRecords>);

impl Disk {
    fn open_at(&self, now: Millis) -> DeletedMessages {
        let time = TestRuntime::starting_at(now);
        let records = Rc::clone(&self.0) as Rc<dyn Records>;
        DeletedMessages::new(records, || "demo".into(), time.runtime.clone())
    }

    fn open(&self) -> DeletedMessages {
        self.open_at(1_000_000)
    }
}

fn kept(deleted: &DeletedMessages, count: Millis) -> Vec<Millis> {
    let all = (1..=count).map(|n| message("ana", n)).collect();
    deleted.keep(all).iter().map(|m| m.sent_at).collect()
}

#[test]
fn single_messages_and_chat_marks_outlast_a_restart_and_go_with_the_record() {
    let disk = Disk::default();
    let deleted = disk.open();
    deleted.add_messages(&[id("ana", 4)]);
    deleted.clear_up_to(&ana(), 2, None);
    let again = disk.open();
    assert_eq!(kept(&again, 6), [3, 5, 6]);
    assert_eq!(again.cleared_up_to(&ana()), Some(2));
    assert!(disk.0.keys().contains(&key()));
    // Signing out or erasing takes the record; what is held in memory goes with it.
    disk.0.remove(&key()).unwrap();
    assert_eq!(kept(&again, 6).len(), 6);
    assert_eq!(again.cleared_up_to(&ana()), None);
}

#[test]
fn a_live_message_is_checked_by_id_alone() {
    let deleted = Disk::default().open();
    deleted.add_messages(&[id("ana", 4)]);
    deleted.add_expired(&[id("ana", 7)]);
    deleted.clear_up_to(&ana(), 100, None);
    assert!(deleted.is_tombstoned(&id("ana", 4)));
    assert!(deleted.is_tombstoned(&id("ana", 7)));
    assert!(!deleted.is_tombstoned(&id("ana", 50)));
}

#[test]
fn a_mark_only_moves_forward_and_nonsense_is_ignored() {
    let deleted = Disk::default().open();
    for sent_at in [5, 3, 0, -1] {
        deleted.clear_up_to(&ana(), sent_at, None);
    }
    assert_eq!(deleted.cleared_up_to(&ana()), Some(5));
}

#[test]
fn a_mark_is_never_later_than_when_it_was_written() {
    let disk = Disk::default();
    let deleted = disk.open_at(500);
    deleted.clear_up_to(&ana(), FAR, Some(1_000));
    assert_eq!(deleted.cleared_up_to(&ana()), Some(1_000));
    deleted.clear_up_to(&other(), FAR, None);
    assert_eq!(deleted.cleared_up_to(&other()), Some(500));
}

#[test]
fn a_synced_delete_keeps_the_servers_time_when_the_local_clock_is_behind_it() {
    let slow = Disk::default().open_at(1_000_000);
    slow.clear_up_to(&ana(), 1_500_000, Some(2_000_000));
    assert_eq!(slow.cleared_up_to(&ana()), Some(1_500_000));
    slow.clear_up_to(&other(), 3_000_000, Some(2_000_000));
    assert_eq!(slow.cleared_up_to(&other()), Some(2_000_000));
}

#[test]
fn a_stored_mark_is_clamped_on_load_to_its_write_time_or_to_now() {
    // A mark without a write time, and one with one; then the clock that loads them.
    let cases = [(900, [900, 700]), (1_000, [1_000, 700])];
    for (now, [unwritten, written]) in cases {
        let disk = Disk::default();
        let record = format!(
            r#"{{"v":2,"data":{{"ids":[],"expired":[],"cleared":{{"{}":{FAR},"{}":{FAR}}},"clearedAt":{{"{}":700}}}}}}"#,
            ana(),
            other(),
            other()
        );
        disk.0.set(&key(), &record).unwrap();
        let deleted = disk.open_at(now);
        assert_eq!(deleted.cleared_up_to(&ana()), Some(unwritten));
        assert_eq!(deleted.cleared_up_to(&other()), Some(written));
        // Written back: a later load with a later clock does not widen it.
        assert_eq!(disk.open_at(FAR).cleared_up_to(&ana()), Some(unwritten));
    }
}

#[test]
fn a_slow_or_wrong_clock_at_load_never_lowers_a_mark() {
    let real = 1_796_083_200_000;
    let cases = [(10_000, 9_000, 500), (real, real - 5_000, real - 5 * DAY)];
    for (wrote, mark, behind) in cases {
        let disk = Disk::default();
        disk.open_at(wrote).clear_up_to(&ana(), mark, None);
        assert_eq!(disk.open_at(behind).cleared_up_to(&ana()), Some(mark));
        assert_eq!(
            disk.open_at(wrote + 60_000).cleared_up_to(&ana()),
            Some(mark)
        );
    }
}

#[test]
fn chat_deletes_have_a_budget_of_their_own() {
    let disk = Disk::default();
    let deleted = disk.open();
    let single = id("sol", 1);
    deleted.add_messages(std::slice::from_ref(&single));
    let mut chat = ids("cy", MAX_CHAT_TOMBSTONES + 5);
    // Newest first, as a chat delete reports them.
    chat.reverse();
    deleted.add_chat_messages(&chat);
    let again = disk.open();
    assert!(again.is_tombstoned(&single));
    assert!(!again.is_tombstoned(&id("cy", 5)));
    assert!(again.is_tombstoned(&id("cy", 6)));
    assert!(again.is_tombstoned(&chat[0]));
    for n in 0..5 {
        let mut more = ids(&format!("x{n}"), 1_000);
        more.reverse();
        deleted.add_chat_messages(&more);
    }
    assert!(
        deleted.is_tombstoned(&single),
        "never evicted by chat deletes"
    );
    assert!(disk.0.get(&key()).unwrap().len() < 250_000);
}

#[test]
fn every_list_is_bounded_and_none_pushes_another_out() {
    let disk = Disk::default();
    let deleted = disk.open();
    deleted.add_messages(&ids("ana", MAX_DELETED_MESSAGES + 3));
    deleted.add_expired(&ids("gone", MAX_EXPIRED_MESSAGES + 5));
    assert!(!deleted.is_tombstoned(&id("ana", 3)));
    assert!(deleted.is_tombstoned(&id("ana", 4)));
    assert!(!deleted.is_tombstoned(&id("gone", 5)));
    assert!(deleted.is_tombstoned(&id("gone", 6)));
}

#[test]
fn the_record_stays_small_at_its_fullest() {
    let disk = Disk::default();
    let deleted = disk.open();
    let author = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d";
    let many = |from: Millis, count: usize| -> Vec<MessageId> {
        (0..i64::try_from(count).unwrap() + 10)
            .map(|n| id(author, from + n))
            .collect()
    };
    let now = 1_790_000_000_000;
    deleted.add_messages(&many(now, MAX_DELETED_MESSAGES));
    deleted.add_expired(&many(now * 2, MAX_EXPIRED_MESSAGES));
    deleted.add_chat_messages(&many(now * 3, MAX_CHAT_TOMBSTONES));
    assert!(disk.0.get(&key()).unwrap().len() < 700_000);
}

#[test]
fn a_version_1_record_holds_the_users_deletes() {
    let disk = Disk::default();
    let record = format!(
        r#"{{"v":1,"data":{{"ids":["old:1"],"cleared":{{"{}":50}}}}}}"#,
        ana()
    );
    disk.0.set(&key(), &record).unwrap();
    let deleted = disk.open();
    assert!(deleted.is_deleted(&message("old", 1)));
    assert_eq!(deleted.cleared_up_to(&ana()), Some(50));
    deleted.add_expired(&[id("gone", 1)]);
    let written = disk.0.get(&key()).unwrap();
    for part in [r#""v":2"#, r#""ids":["old:1"]"#, r#""expired":["gone:1"]"#] {
        assert!(written.contains(part), "{part} in {written}");
    }
}

#[test]
fn a_damaged_record_and_another_accounts_are_passed_over() {
    let disk = Disk::default();
    disk.0.set(&key(), "{not json").unwrap();
    let deleted = disk.open();
    assert_eq!(kept(&deleted, 2).len(), 2);
    deleted.add_messages(&[id("ana", 1)]);
    let time = TestRuntime::starting_at(0);
    let records = Rc::clone(&disk.0) as Rc<dyn Records>;
    let theirs = DeletedMessages::new(records, || "other".into(), time.runtime.clone());
    assert_eq!(kept(&theirs, 2).len(), 2);
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Op {
    Add {
        add: String,
        ids: Vec<MessageId>,
    },
    #[serde(rename_all = "camelCase")]
    Clear {
        clear: ConversationId,
        sent_at: Millis,
        at: Option<Millis>,
    },
    Restart {
        restart: Millis,
    },
}

#[derive(Debug, Deserialize)]
struct Given {
    start: Option<String>,
    ops: Vec<Op>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct After {
    marks: [Option<Millis>; 2],
    #[serde(deserialize_with = "parsed")]
    stored: Option<Value>,
}

fn parsed<'de, D: serde::Deserializer<'de>>(stored: D) -> Result<Option<Value>, D::Error> {
    Ok(Option::<String>::deserialize(stored)?.map(|raw| json(&raw)))
}

/// The order of the fields does not matter; a damaged record is compared as text.
fn json(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|_| raw.into())
}

#[test]
fn the_record_is_the_old_apps() {
    common::replay("deleted_messages", |given: &Given| -> Vec<After> {
        let disk = Disk::default();
        if let Some(start) = &given.start {
            disk.0.set(&key(), start).unwrap();
        }
        let mut deleted = disk.open_at(1_000);
        let chats = [ana(), ConversationId::group("g1")];
        let after = |op: &Op| {
            match op {
                Op::Add { add, ids } => match add.as_str() {
                    "deleted" => deleted.add_messages(ids),
                    "expired" => deleted.add_expired(ids),
                    _ => deleted.add_chat_messages(ids),
                },
                Op::Clear { clear, sent_at, at } => deleted.clear_up_to(clear, *sent_at, *at),
                Op::Restart { restart } => deleted = disk.open_at(*restart),
            }
            After {
                marks: [0, 1].map(|n| deleted.cleared_up_to(&chats[n])),
                stored: disk.0.get(&key()).map(|raw| json(&raw)),
            }
        };
        given.ops.iter().map(after).collect()
    });
}
