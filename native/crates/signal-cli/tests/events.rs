//! What the stream brings: its order, the positions, and what is checked on the way.

#![allow(
    clippy::needless_pass_by_value,
    reason = "fixtures read better by value"
)]

mod fake;

use fake::*;
use serde_json::{Value, json};
use snowdrop_core::ErrorKind;
use snowdrop_core::backend::{ChatBackend, Event};
use snowdrop_core::stores::session::BackfillStatus;

fn group_kit(admins: &[&str]) -> Kit {
    let fake = Fake::default();
    defaults(&fake);
    fake.on(
        "listGroups",
        json!([group_row("Hikers", &[ME, ALICE], admins)]),
    );
    fake.on(
        "listContacts",
        json!([
            { "uuid": ALICE, "number": ALICE_NUMBER, "givenName": "Alice", "name": "Alice" },
        ]),
    );
    let mut kit = kit_of(fake, None);
    kit.connect().expect("connects");
    kit.forget();
    kit
}

fn update(at: i64) -> Value {
    in_group(text(ALICE, at, ""), true)
}

#[test]
fn a_message_lists_its_chat_first_and_its_position_comes_last() {
    let mut kit = connected();
    kit.forget();
    kit.receive(text(ALICE, NOW, "hi"), "c1");
    let told = names(&kit.take_events());
    assert_eq!(
        told,
        [
            format!("chat:{ALICE}"),
            "message:hi".to_owned(),
            "checkpoint:c1".to_owned()
        ]
    );
    // An older one does not raise the chat.
    kit.receive(text(ALICE, NOW - 5, "earlier"), "c2");
    assert_eq!(
        names(&kit.take_events()),
        ["message:earlier", "checkpoint:c2"]
    );
    // An event nobody understands still moves the position; one without a position does not.
    kit.event("somethingNew", json!({}), "c3");
    kit.event("receive", json!("not json"), "c4");
    kit.event("somethingNew", json!({}), "");
    assert_eq!(
        names(&kit.take_events()),
        ["checkpoint:c3", "checkpoint:c4"]
    );
}

#[test]
fn a_stored_position_is_where_the_stream_goes_on_after_a_restart() {
    let mut kit = connected();
    kit.backend.acknowledge("c7");
    assert_eq!(kit.fake.acknowledged.borrow().as_slice(), ["c7"]);
    kit.run(|b| async move { b.disconnect().await })
        .expect("disconnects");
    kit.backend.acknowledge("c8");
    assert_eq!(
        kit.fake.acknowledged.borrow().len(),
        1,
        "not for a closed connection"
    );
    kit.connect().expect("connects");
    assert_eq!(kit.fake.subscriptions.borrow().last().expect("one").1, "c7");
}

#[test]
fn what_is_learnt_about_people_is_kept_and_keeps_one_chat() {
    let mut kit = connected();
    kit.receive(
        json!({
            "sourceUuid": ALICE, "sourceNumber": ALICE_NUMBER, "timestamp": NOW,
            "dataMessage": { "timestamp": NOW, "message": "hi" },
        }),
        "c1",
    );
    let stored = kit.values.0.borrow();
    assert!(
        stored
            .values()
            .any(|v| v.contains(ALICE_NUMBER) && v.contains(ALICE)),
        "{stored:?}"
    );
}

#[test]
fn a_group_update_holds_back_what_came_after_it() {
    let mut kit = group_kit(&[ALICE]);
    let changed = json!([group_row("Climbers", &[ME, ALICE], &[ALICE])]);
    kit.fake.reply(
        "listGroups",
        Reply::After(100, Box::new(Reply::Result(changed))),
    );
    kit.receive(update(NOW), "c1");
    kit.receive(in_group(text(ALICE, NOW + 1, "new name"), false), "c2");
    kit.event("receiveCatchingUp", Value::Null, "");
    kit.event("receiveCaughtUp", Value::Null, "c3");
    // Only what goes past the queue has been told.
    assert_eq!(names(&kit.take_events()), ["CatchingUp"]);
    assert!(kit.backend.has_pending_events());
    kit.pass(1);
    assert!(!kit.backend.has_pending_events());
    let told = kit.take_events();
    assert_eq!(
        names(&told),
        [
            "chat:Climbers",
            "Alice changed the group name to \"Climbers\".",
            "checkpoint:c1",
            "message:new name",
            "checkpoint:c2",
            "CaughtUp",
            "checkpoint:c3",
        ]
    );
    assert!(told.contains(&Event::CaughtUp(Some(1))));
}

#[test]
fn several_updates_queued_together_say_one_thing() {
    let mut kit = group_kit(&[ALICE]);
    let changed = json!([group_row("Climbers", &[ME, ALICE, BOB], &[ALICE])]);
    kit.fake.reply(
        "listGroups",
        Reply::After(100, Box::new(Reply::Result(changed))),
    );
    // Something ahead of them keeps the queue busy.
    kit.receive(admin_delete(BOB, NOW - 1), "c0");
    kit.receive(update(NOW), "c1");
    kit.receive(update(NOW + 1), "c2");
    kit.pass(1);
    assert_eq!(
        names(&kit.take_events()),
        [
            "checkpoint:c0".to_owned(),
            "checkpoint:c1".to_owned(),
            "chat:Climbers".to_owned(),
            format!("Alice changed the group name to \"Climbers\". {BOB} joined the group."),
            "checkpoint:c2".to_owned(),
        ]
    );
    // One listing for the delete, one for the two updates.
    assert_eq!(kit.fake.count("listGroups"), 2);
}

#[test]
fn a_new_group_says_who_added_us_and_leaving_says_so() {
    let fake = Fake::default();
    defaults(&fake);
    let mut kit = kit_of(fake, None);
    kit.connect().expect("connects");
    kit.fake.on(
        "listGroups",
        json!([group_row("Hikers", &[ME, ALICE], &[ALICE])]),
    );
    kit.forget();
    kit.receive(update(NOW), "c1");
    let told = names(&kit.take_events());
    assert!(
        told.contains(&format!("{ALICE} added you to the group.")),
        "{told:?}"
    );

    let mut row = group_row("Hikers", &[ALICE], &[ALICE]);
    row["isMember"] = false.into();
    kit.fake.on("listGroups", json!([row]));
    kit.receive(update(NOW + 1), "c2");
    let told = names(&kit.take_events());
    assert!(
        told.contains(&"You are no longer a member of this group.".to_owned()),
        "{told:?}"
    );
    assert!(
        kit.values.0.borrow().values().any(|v| v.contains(GROUP)),
        "remembered as left"
    );
}

#[test]
fn a_group_that_cannot_be_listed_is_tried_twice_and_still_says_it_changed() {
    let mut kit = group_kit(&[ALICE]);
    kit.fake.reply("listGroups", Reply::Fail(ErrorKind::Io));
    kit.receive(update(NOW), "c1");
    assert_eq!(kit.fake.count("listGroups"), 2);
    assert_eq!(
        names(&kit.take_events()),
        ["The group was updated.", "checkpoint:c1"]
    );
}

fn admin_delete(from: &str, at: i64) -> Value {
    let mut envelope = in_group(text(from, at, ""), false);
    envelope["dataMessage"]["adminDelete"] =
        json!({ "targetAuthorUuid": ME, "targetSentTimestamp": NOW - 10 });
    envelope
}

fn pin(from: &str, at: i64) -> Value {
    let mut envelope = in_group(text(from, at, ""), false);
    envelope["dataMessage"]["pinMessage"] =
        json!({ "targetAuthorUuid": ME, "targetSentTimestamp": NOW - 10 });
    envelope
}

#[test]
fn only_an_admin_deletes_for_others_asking_again_before_saying_no() {
    let mut kit = group_kit(&[ALICE]);
    let deleted = |kit: &mut Kit| names(&kit.take_events()).contains(&"Deleted".to_owned());
    kit.receive(admin_delete(ALICE, NOW), "");
    assert!(deleted(&mut kit));
    assert_eq!(kit.fake.count("listGroups"), 0, "a cached yes is enough");

    kit.receive(admin_delete(BOB, NOW + 1), "");
    assert!(!deleted(&mut kit));
    assert_eq!(kit.fake.count("listGroups"), 1);

    // Promoted since the group was listed.
    let promoted = json!([group_row("Hikers", &[ME, ALICE, BOB], &[ALICE, BOB])]);
    kit.fake.on("listGroups", promoted);
    kit.receive(admin_delete(BOB, NOW + 2), "");
    assert!(deleted(&mut kit));
}

#[test]
fn any_member_pins_unless_only_admins_edit_the_group() {
    let pinned = |kit: &mut Kit| names(&kit.take_events()).contains(&"Pinned".to_owned());
    let mut open = group_kit(&[ALICE]);
    open.receive(pin(BOB, NOW), "");
    assert!(pinned(&mut open));

    let mut strict = group_kit(&[ALICE]);
    let mut row = group_row("Hikers", &[ME, ALICE, BOB], &[ALICE]);
    row["permissionEditDetails"] = "ONLY_ADMINS".into();
    row["permissionAddMember"] = "ONLY_ADMINS".into();
    row["permissionSendMessage"] = "EVERY_MEMBER".into();
    strict.fake.on("listGroups", json!([row]));
    strict
        .run(|b| async move { b.sync_contacts().await })
        .expect("lists");
    strict.take_events();
    strict.receive(pin(BOB, NOW), "");
    assert!(!pinned(&mut strict));
    strict.receive(pin(ALICE, NOW + 1), "");
    assert!(pinned(&mut strict));
}

#[test]
fn a_timer_changes_the_chat() {
    let mut kit = group_kit(&[ALICE]);
    let mut envelope = in_group(text(ALICE, NOW, ""), false);
    envelope["dataMessage"]["isExpirationUpdate"] = true.into();
    envelope["dataMessage"]["expiresInSeconds"] = 60.into();
    kit.receive(envelope, "");
    let timer = kit.take_events().into_iter().find_map(|e| match e {
        Event::ConversationUpdated(c) => Some(c.expire_timer_sec),
        _ => None,
    });
    assert_eq!(timer, Some(60));
}

#[test]
fn a_stranger_is_looked_up_once_after_a_pause() {
    let mut kit = connected();
    kit.forget();
    kit.receive(text(ALICE, NOW, "one"), "");
    kit.receive(text(ALICE, NOW + 1, "two"), "");
    kit.pass(9);
    assert_eq!(kit.fake.count("listContacts"), 0);
    kit.pass(2);
    assert_eq!(kit.fake.count("listContacts"), 1);
    // The listing did not tell us about them: asking again is only load.
    kit.receive(text(ALICE, NOW + 2, "three"), "");
    kit.pass(60);
    assert_eq!(kit.fake.count("listContacts"), 1);
}

#[test]
fn notifications_besides_messages_go_past_the_queue() {
    let mut kit = connected();
    kit.forget();
    kit.event("receiveConfigurationChanged", json!({}), "");
    let backfill = json!({
        "targetAuthor": ALICE, "targetTimestamp": "42", "status": "ready", "attachmentIds": ["a1"],
    });
    kit.event("attachmentBackfill", backfill.clone(), "");
    let mut wrong = backfill;
    wrong["status"] = "maybe".into();
    kit.event("attachmentBackfill", wrong, "");
    let told = kit.take_events();
    assert_eq!(names(&told), ["PhonePrivacyChanged", "Backfill"]);
    assert!(matches!(
        &told[1],
        Event::Backfill { status: BackfillStatus::Ready, target, ids }
            if target.sent_at == 42 && ids == &["a1"]
    ));
}

#[test]
fn a_synced_contacts_list_is_read_again_without_holding_the_queue() {
    let mut kit = connected();
    kit.forget();
    kit.fake.reply("listContacts", Reply::Never);
    let sync = json!({
        "sourceUuid": ME, "timestamp": NOW,
        "syncMessage": { "type": "CONTACTS_SYNC" },
    });
    kit.receive(sync, "c1");
    assert_eq!(kit.fake.count("listContacts"), 1);
    assert_eq!(kit.fake.count("listGroups"), 1);
    assert_eq!(names(&kit.take_events()), ["checkpoint:c1"]);
}

#[test]
fn the_groups_are_listed_again_until_their_number_settles() {
    let fake = Fake::default();
    defaults(&fake);
    let mut kit = kit_of(fake, None);
    kit.connect().expect("connects");
    kit.pass(6);
    assert_eq!(kit.fake.count("listGroups"), 2);
    kit.fake
        .on("listGroups", json!([group_row("Hikers", &[ME], &[ME])]));
    kit.pass(20);
    assert_eq!(kit.fake.count("listGroups"), 3);
    kit.pass(60);
    assert_eq!(kit.fake.count("listGroups"), 4);
    kit.pass(600);
    assert_eq!(kit.fake.count("listGroups"), 4, "settled");
}
