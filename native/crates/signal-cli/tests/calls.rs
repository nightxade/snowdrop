//! What the user does: what goes to signal-cli, and what comes of the answer.

#![allow(
    clippy::needless_pass_by_value,
    reason = "fixtures read better by value"
)]

mod fake;

use std::path::PathBuf;
use std::sync::Arc;

use fake::*;
use serde_json::{Value, json};
use snowdrop_core::backend::*;
use snowdrop_core::{ErrorKind, Outcome};
use snowdrop_domain::message::{Quote, StickerContent};
use snowdrop_domain::recipient::RecipientQuery;
use snowdrop_domain::{ContactId, ConversationId};

fn alice() -> ConversationId {
    ConversationId::direct(&ALICE.into())
}

fn hikers() -> ConversationId {
    ConversationId::group(GROUP)
}

fn mine() -> ConversationId {
    ConversationId::direct(&ME.into())
}

fn by(author: &str, sent_at: i64) -> MessageRef {
    MessageRef {
        author: author.into(),
        sent_at,
    }
}

fn file(name: &str, content_type: &str, data: FileData) -> OutgoingFile {
    OutgoingFile {
        name: name.into(),
        content_type: content_type.into(),
        data,
        size: None,
        voice_note: false,
    }
}

fn bytes(size: usize) -> FileData {
    FileData::Memory(Arc::from(vec![7_u8; size]))
}

fn sent(at: i64) -> Value {
    json!({ "timestamp": at, "results": [{ "type": "SUCCESS" }] })
}

fn text_of(body: &str, files: Vec<OutgoingFile>) -> OutgoingContent {
    OutgoingContent::Text(OutgoingText {
        body: body.into(),
        ranges: Vec::new(),
        files,
        custom_emoji: Vec::new(),
        preview: None,
    })
}

fn send(
    kit: &mut Kit,
    chat: ConversationId,
    content: OutgoingContent,
) -> Result<SendResult, snowdrop_core::Error> {
    let input = SendInput {
        chat,
        content,
        quote: None,
    };
    kit.run(|b| async move { b.send(input).await })
}

fn ready() -> Kit {
    let mut kit = connected();
    kit.fake.on("send", sent(NOW + 1));
    kit.forget();
    kit
}

#[test]
fn a_send_answers_with_signals_time_and_lists_the_chat() {
    let mut kit = ready();
    let mut reply = sent(NOW + 1);
    reply["results"] = json!([
        { "type": "SUCCESS" },
        { "type": "UNREGISTERED_FAILURE", "recipientAddress": { "uuid": BOB } },
    ]);
    kit.fake.on("send", reply);
    let result = send(&mut kit, alice(), text_of("hello", Vec::new())).expect("sends");
    assert_eq!(result.sent_at, NOW + 1);
    assert_eq!(result.attachments, None);
    assert_eq!(result.failures.len(), 1);
    assert_eq!(result.failures[0].reason, FailureReason::Unregistered);
    assert_eq!(
        kit.fake.last("send"),
        json!({ "account": ME, "recipient": [ALICE], "message": "hello" })
    );
    assert_eq!(names(&kit.take_events()), [format!("chat:{ALICE}")]);
    send(&mut kit, mine(), text_of("note", Vec::new())).expect("sends");
    assert_eq!(kit.fake.last("send")["noteToSelf"], true);
}

#[test]
fn files_go_inline_or_by_path_and_staged_ones_are_removed() {
    let mut kit = ready();
    let big = 9 * 1024 * 1024;
    let files = vec![
        file("a.png", "image/png", bytes(3)),
        file("big.bin", "application/zip", bytes(big)),
        file(
            "b.gif",
            "image/gif",
            FileData::Disk(PathBuf::from("/nowhere/b.gif")),
        ),
    ];
    let result = send(&mut kit, alice(), text_of("", files)).expect("sends");
    let params = kit.fake.last("send");
    let attached = params["attachment"].as_array().expect("three");
    assert!(
        attached[0]
            .as_str()
            .expect("text")
            .starts_with("data:image/png")
    );
    assert_eq!(attached[1], "/staged/big.bin");
    assert_eq!(kit.fake.unstaged.borrow().as_slice(), ["/staged/big.bin"]);
    let records = result.attachments.expect("records");
    assert_eq!(
        records[0].url.as_deref(),
        Some("data:image/webp;base64,AAAA")
    );
    assert_eq!(
        (records[0].width, records[0].height),
        (Some(640), Some(480))
    );
    assert!(records[0].id.starts_with("local:") && records[0].id.ends_with(":0"));
    assert_eq!(records[1].url, None);
    assert_eq!(records[2].url, None, "a GIF is shown from the original");
    assert_eq!(records[2].size, Some(9));
}

#[test]
fn a_staged_file_goes_away_however_the_send_ends() {
    let mut kit = ready();
    kit.fake.reply("send", Reply::Error(-3, "disk"));
    let files = vec![file("big.bin", "application/zip", bytes(9 * 1024 * 1024))];
    send(&mut kit, alice(), text_of("", files.clone())).expect_err("fails");
    assert_eq!(kit.fake.unstaged.borrow().len(), 1);

    // Given up on while signal-cli has it.
    kit.fake.reply("send", Reply::Never);
    let backend = kit.backend.clone();
    let input = SendInput {
        chat: alice(),
        content: text_of("", files),
        quote: None,
    };
    let task = kit.time.runtime.spawn(async move {
        let _ = backend.send(input).await;
    });
    kit.time.settle();
    assert_eq!(kit.fake.unstaged.borrow().len(), 1);
    drop(task);
    kit.time.settle();
    assert_eq!(kit.fake.unstaged.borrow().len(), 2);
}

#[test]
fn a_file_that_cannot_be_staged_goes_inline_only_if_the_daemon_takes_it() {
    let mut old = kit();
    old.fake.reply("version", Reply::Error(-32601, "old"));
    old.connect().expect("connects");
    old.fake.no_staging.set(true);
    old.fake.on("send", sent(NOW));
    let files = |size| vec![file("big.bin", "application/zip", bytes(size))];
    send(&mut old, alice(), text_of("", files(9 * 1024 * 1024))).expect("small enough");
    let error = send(&mut old, alice(), text_of("", files(15_000_000))).expect_err("too long");
    assert_eq!(error.kind, ErrorKind::User);
    assert_eq!(old.fake.count("send"), 1);

    let mut new = ready();
    new.fake.no_staging.set(true);
    send(&mut new, alice(), text_of("", files(15_000_000))).expect("takes long lines");
    let error = send(&mut new, alice(), text_of("", files(0))).expect_err("empty");
    assert_eq!(error.kind, ErrorKind::User);
}

#[test]
fn stickers_and_polls_are_sent_their_own_way() {
    let mut kit = ready();
    let sticker = |pack: &str| {
        OutgoingContent::Sticker(StickerContent {
            pack_id: pack.into(),
            sticker_id: 3,
            emoji: None,
            url: None,
            backup_attachment: None,
        })
    };
    send(&mut kit, alice(), sticker("ab12")).expect("sends");
    assert_eq!(kit.fake.last("send")["sticker"], "ab12:3");
    let error = send(&mut kit, alice(), sticker("../x")).expect_err("not a pack");
    assert_eq!(error.kind, ErrorKind::User);
    kit.fake.on("sendPollCreate", sent(NOW + 2));
    let poll = OutgoingContent::Poll(OutgoingPoll {
        question: "Tea?".into(),
        options: vec!["yes".into(), "no".into()],
        allow_multiple: false,
    });
    assert_eq!(
        send(&mut kit, hikers(), poll).expect("sends").sent_at,
        NOW + 2
    );
    assert_eq!(kit.fake.last("sendPollCreate")["groupId"], GROUP);
}

#[test]
fn custom_emoji_only_go_to_a_daemon_that_delivers_them() {
    let emoji = || {
        OutgoingContent::Text(OutgoingText {
            body: ":cat:".into(),
            ranges: Vec::new(),
            files: Vec::new(),
            custom_emoji: vec![OutgoingEmoji {
                name: "cat".into(),
                image: Media {
                    content_type: "image/png".into(),
                    bytes: Arc::from(vec![1_u8]),
                },
            }],
            preview: None,
        })
    };
    let mut new = ready();
    send(&mut new, alice(), emoji()).expect("sends");
    assert_eq!(new.fake.last("send")["customEmoji"][0]["name"], "cat");
    let mut old = kit();
    old.fake.reply("version", Reply::Error(-32601, "old"));
    old.connect().expect("connects");
    old.fake.on("send", sent(NOW));
    send(&mut old, alice(), emoji()).expect("sends");
    assert_eq!(old.fake.last("send").get("customEmoji"), None);
}

#[test]
fn an_edit_repeats_what_was_quoted_and_may_be_tried_again() {
    let mut kit = ready();
    let quote = Quote {
        author_id: ALICE.into(),
        sent_at: NOW - 100,
        text: "lunch?".into(),
        ranges: None,
        attachments: None,
        sticker: None,
    };
    let input = SendInput {
        chat: alice(),
        content: text_of("yse", Vec::new()),
        quote: Some(quote),
    };
    kit.run(|b| async move { b.send(input).await })
        .expect("sends");
    let edit = || EditInput {
        chat: alice(),
        target_sent_at: NOW + 1,
        body: "yes".into(),
        ranges: Vec::new(),
        quote: None,
        custom_emoji: Vec::new(),
        preview: None,
    };
    let first = edit();
    kit.run(|b| async move { b.edit(first).await })
        .expect("edits");
    let params = kit.fake.last("send");
    assert_eq!(params["editTimestamp"], NOW + 1);
    assert_eq!(params["quoteMessage"], "lunch?");
    assert_eq!(params["quoteTimestamp"], NOW - 100);
    kit.fake.reply("send", Reply::Raw(json!({})));
    let again = edit();
    let error = kit
        .run(|b| async move { b.edit(again).await })
        .expect_err("fails");
    assert_eq!(error.outcome, Outcome::NotSent);
}

#[test]
fn actions_name_the_chat_and_the_message() {
    let mut kit = ready();
    let target = by(ALICE, 7);
    let react = ReactInput {
        chat: hikers(),
        target: target.clone(),
        emoji: "x".into(),
        remove: true,
    };
    kit.run(|b| async move { b.react(react).await })
        .expect("reacts");
    assert_eq!(
        kit.fake.last("sendReaction"),
        json!({ "account": ME, "groupId": GROUP, "targetAuthor": ALICE,
                "targetTimestamp": 7, "emoji": "x", "remove": true })
    );
    kit.run(|b| async move { b.delete_for_everyone(&alice(), 9).await })
        .expect("deletes");
    assert_eq!(kit.fake.last("remoteDelete")["targetTimestamp"], 9);
    let t = target.clone();
    kit.run(|b| async move { b.admin_delete(&hikers(), &t).await })
        .expect("deletes");
    assert_eq!(kit.fake.last("sendAdminDelete")["targetAuthor"], ALICE);
    let t = target.clone();
    let error = kit
        .run(|b| async move { b.admin_delete(&alice(), &t).await })
        .expect_err("no");
    assert_eq!(error.kind, ErrorKind::User);
    for (pin, method) in [(true, "sendPinMessage"), (false, "sendUnpinMessage")] {
        let input = PinInput {
            chat: hikers(),
            target: target.clone(),
            pin,
            seconds: None,
        };
        kit.run(|b| async move { b.pin(input).await })
            .expect("pins");
        let params = kit.fake.last(method);
        assert_eq!(params.get("pinDuration").is_some(), pin);
    }
    kit.run(|b| async move { b.end_poll(&hikers(), 11).await })
        .expect("ends");
    assert_eq!(kit.fake.last("sendPollTerminate")["pollTimestamp"], 11);
    for typing in [true, false] {
        kit.run(|b| async move { b.set_typing(&alice(), typing).await })
            .expect("types");
        assert_eq!(kit.fake.last("sendTyping")["stop"], !typing);
    }
    kit.run(|b| async move { b.set_typing(&mine(), true).await })
        .expect("nothing to tell");
    assert_eq!(kit.fake.count("sendTyping"), 2);
}

fn read(
    kit: &mut Kit,
    messages: Vec<MessageRef>,
    sync_only: bool,
) -> Result<Option<ReadSummary>, snowdrop_core::Error> {
    kit.run(|b| async move { b.mark_read(&alice(), &messages, sync_only).await })
}

#[test]
fn reading_is_told_to_each_author_once() {
    let mut kit = ready();
    let messages = vec![by(ALICE, 1), by(BOB, 2), by(ALICE, 3), by(ME, 4)];
    read(&mut kit, messages.clone(), false).expect("told");
    let receipts = kit.fake.params("sendReceipt");
    assert_eq!(receipts.len(), 2);
    assert_eq!(receipts[0]["recipient"], ALICE);
    assert_eq!(receipts[0]["targetTimestamp"], json!([1, 3]));
    assert_eq!(receipts[0].get("syncOnly"), None);
    read(&mut kit, messages, true).expect("told");
    let receipts = kit.fake.params("sendReceipt");
    assert_eq!(receipts.len(), 5, "our own devices hear of our own too");
    assert_eq!(receipts[4]["syncOnly"], true);
}

#[test]
fn a_receipt_that_partly_fails_says_so() {
    let mut kit = ready();
    kit.fake.on_with("sendReceipt", |p| {
        if p["recipient"] == BOB {
            Reply::Error(-3, "network")
        } else {
            Reply::Result(json!({ "results": [{ "type": "SUCCESS" }] }))
        }
    });
    let summary = read(&mut kit, vec![by(ALICE, 1), by(BOB, 2)], false)
        .expect("partly")
        .expect("a summary");
    let failure = summary.failure.expect("partly");
    assert_eq!(
        (failure.failed, failure.of, failure.first.kind),
        (1, 2, ErrorKind::Io)
    );
    assert_eq!(summary.receipt, ReceiptOutcome::Failed("unknown".into()));
    assert_eq!(summary.sync, SyncOutcome::Failed("unknown".into()));
    let error = read(&mut kit, vec![by(BOB, 2)], false).expect_err("all of them");
    assert_eq!(error.kind, ErrorKind::Io);
}

#[test]
fn an_old_daemon_cannot_tell_only_our_devices() {
    let mut old = kit();
    old.fake.reply("version", Reply::Error(-32601, "old"));
    old.connect().expect("connects");
    read(&mut old, vec![by(ALICE, 1)], true).expect("nothing to do");
    assert_eq!(old.fake.count("sendReceipt"), 0);
    old.run(|b| async move { b.sync_delete_for_me(&alice(), &[by(ALICE, 1)]).await })
        .expect("nothing to do");
    assert_eq!(old.fake.count("sendDeleteForMeSync"), 0);
    let ids = vec!["a".to_owned()];
    let gone = old
        .run(|b| async move { b.delete_attachments(&ids).await })
        .expect("none");
    assert_eq!(gone, 0);
    let error = old
        .run(|b| async move { b.phone_privacy().await })
        .expect_err("unknown");
    assert_eq!(error.kind, ErrorKind::User);
}

#[test]
fn delete_for_me_goes_to_our_devices() {
    let mut kit = ready();
    let messages = vec![by(ALICE, 1), by(ME, 2)];
    kit.run(|b| async move { b.sync_delete_for_me(&alice(), &messages).await })
        .expect("syncs");
    assert_eq!(
        kit.fake.last("sendDeleteForMeSync"),
        json!({ "account": ME, "recipient": ALICE, "messages": [
            { "author": ALICE, "targetTimestamp": 1 }, { "author": ME, "targetTimestamp": 2 }] })
    );
    kit.fake.on("deleteAttachments", json!({ "deleted": 2 }));
    let ids = vec!["a".to_owned(), "b".to_owned()];
    let gone = kit
        .run(|b| async move { b.delete_attachments(&ids).await })
        .expect("deletes");
    assert_eq!(gone, 2);
}

#[test]
fn a_timer_is_set_and_said() {
    let mut kit = ready();
    kit.run(|b| async move { b.set_expire_timer(&alice(), 60).await })
        .expect("sets");
    // It takes one recipient, and not a list like most.
    assert_eq!(
        kit.fake.last("updateContact"),
        json!({ "account": ME, "recipient": ALICE, "expiration": 60 })
    );
    let told = names(&kit.take_events());
    assert!(
        told.iter()
            .any(|n| n.starts_with("You set disappearing messages")),
        "{told:?}"
    );
}

/// The times of the system lines told since the last look.
fn line_times(kit: &mut Kit) -> Vec<i64> {
    let events = kit.take_events();
    let messages = events.into_iter().filter_map(|event| match event {
        Event::Message { message, .. } => Some(message.sent_at),
        _ => None,
    });
    messages.collect()
}

#[test]
fn what_we_did_is_said_at_the_time_signal_gave_it() {
    let mut kit = kit();
    let hikers_row = group_row("Hikers", &[ME, ALICE], &[ME]);
    kit.fake.on("listGroups", json!([hikers_row]));
    kit.connect().expect("connects");
    kit.forget();
    for method in ["updateContact", "updateGroup", "quitGroup"] {
        kit.fake.on(method, json!({ "timestamp": NOW + 7 }));
    }
    for chat in [alice(), hikers()] {
        kit.run(|b| async move { b.set_expire_timer(&chat, 60).await })
            .expect("sets");
        assert_eq!(line_times(&mut kit), [NOW + 7]);
    }
    let last = kit.fake.waits.borrow().last().cloned();
    assert_eq!(last, Some(("updateGroup".to_owned(), 30)));
    kit.run(|b| async move { b.leave_group(&hikers(), &[]).await })
        .expect("leaves");
    assert_eq!(line_times(&mut kit), [NOW + 7]);

    // Without one it is when the answer came.
    let slow = Reply::After(2_000, Box::new(Reply::Result(json!({}))));
    kit.fake.reply("updateContact", slow);
    let backend = kit.backend.clone();
    let task = kit.time.runtime.spawn(async move {
        backend.set_expire_timer(&alice(), 0).await.expect("sets");
    });
    kit.pass(2);
    assert_eq!(line_times(&mut kit), [NOW + 2_000]);
    drop(task);
}

#[test]
fn a_change_to_a_group_we_had_not_listed_is_said() {
    let mut kit = ready();
    kit.fake.on("updateGroup", json!({ "timestamp": NOW + 7 }));
    let row = group_row("Climbers", &[ME, ALICE], &[ME]);
    kit.fake.on("listGroups", json!([row]));
    let change = GroupChange {
        title: Some("Climbers".into()),
        ..GroupChange::default()
    };
    kit.run(|b| async move { b.update_group(&hikers(), change).await })
        .expect("changes");
    let told = names(&kit.take_events());
    assert!(
        told.contains(&"You updated the group.".to_owned()),
        "{told:?}"
    );
}

#[test]
fn a_group_is_made_changed_and_left() {
    let mut kit = ready();
    kit.fake.on(
        "updateGroup",
        json!({ "groupId": GROUP, "timestamp": NOW + 5 }),
    );
    kit.fake.on(
        "listGroups",
        json!([group_row("Hikers", &[ME, ALICE], &[ME])]),
    );
    let group = NewGroup {
        title: "Hikers".into(),
        members: vec![ALICE.into()],
        avatar: Some(Media {
            content_type: "image/png".into(),
            bytes: Arc::from(vec![1_u8]),
        }),
    };
    let made = kit
        .run(|b| async move { b.create_group(group).await })
        .expect("makes");
    assert!(
        made.avatar_url.is_some(),
        "signal-cli lists no photo, so it is kept"
    );
    let told = names(&kit.take_events());
    assert!(
        told.contains(&"You created the group.".to_owned()),
        "{told:?}"
    );

    kit.fake.on(
        "listGroups",
        json!([group_row("Climbers", &[ME, ALICE], &[ME])]),
    );
    let change = GroupChange {
        title: Some("Climbers".into()),
        ..GroupChange::default()
    };
    kit.run(|b| async move { b.update_group(&hikers(), change).await })
        .expect("changes");
    let told = names(&kit.take_events());
    assert!(
        told.contains(&"You changed the group name to \"Climbers\".".to_owned()),
        "{told:?}"
    );

    let mut left = group_row("Climbers", &[ALICE], &[ALICE]);
    left["isMember"] = false.into();
    kit.fake.on("listGroups", json!([left]));
    let admins = [ContactId::from(ALICE)];
    kit.run(|b| async move { b.leave_group(&hikers(), &admins).await })
        .expect("leaves");
    assert_eq!(kit.fake.last("quitGroup")["admin"], json!([ALICE]));
    let told = names(&kit.take_events());
    assert_eq!(told, ["chat:Climbers", "You left the group."]);
    let error = kit
        .run(|b| async move { b.leave_group(&alice(), &[]).await })
        .expect_err("no");
    assert_eq!(error.kind, ErrorKind::User);
}

#[test]
fn people_are_looked_up_by_number_or_name() {
    let mut kit = ready();
    let row = json!([{ "recipient": ALICE_NUMBER, "uuid": ALICE, "isRegistered": true }]);
    kit.fake.on("getUserStatus", row);
    let query = RecipientQuery::Phone(ALICE_NUMBER.into());
    let found = kit
        .run(|b| async move { b.look_up(query).await })
        .expect("asks");
    assert_eq!(
        found,
        Lookup::Found {
            id: ALICE.into(),
            number: Some(ALICE_NUMBER.into()),
            username: None,
            name: None,
        }
    );
    kit.fake
        .on("getUserStatus", json!([{ "isRegistered": false }]));
    let query = RecipientQuery::Username("sam.01".into());
    let found = kit
        .run(|b| async move { b.look_up(query).await })
        .expect("asks");
    assert_eq!(found, Lookup::NotRegistered);
    assert_eq!(
        kit.fake.last("getUserStatus")["username"],
        json!(["sam.01"])
    );
    kit.fake.reply("getUserStatus", Reply::Error(-5, "later"));
    let query = RecipientQuery::Username("sam.01".into());
    let found = kit
        .run(|b| async move { b.look_up(query).await })
        .expect("answers");
    assert_eq!(found, Lookup::RateLimited);
}

#[test]
fn requests_and_blocking_go_to_the_phone() {
    let mut kit = ready();
    kit.run(|b| async move { b.answer_request(&alice(), RequestAnswer::Accept).await })
        .expect("answers");
    assert_eq!(
        kit.fake.last("sendMessageRequestResponse")["type"],
        "accept"
    );
    assert_eq!(kit.fake.count("quitGroup"), 0);
    kit.run(|b| async move { b.answer_request(&hikers(), RequestAnswer::Delete).await })
        .expect("answers");
    assert_eq!(kit.fake.last("quitGroup")["delete"], true);
    kit.run(|b| async move { b.set_blocked(&alice(), true).await })
        .expect("blocks");
    assert_eq!(kit.fake.last("block")["recipient"], json!([ALICE]));
    kit.run(|b| async move { b.set_blocked(&hikers(), false).await })
        .expect("unblocks");
    assert_eq!(kit.fake.last("unblock")["groupId"], json!([GROUP]));
    kit.run(|b| async move { b.set_blocked(&mine(), true).await })
        .expect("nothing");
    assert_eq!(kit.fake.count("block"), 1);
}

#[test]
fn safety_numbers_are_read_and_trusted() {
    let mut kit = ready();
    kit.fake.on(
        "listIdentities",
        json!([{ "uuid": ALICE, "safetyNumber": "12345 67890", "scannableSafetyNumber": "AQI=",
                 "trustLevel": "TRUSTED_VERIFIED" }]),
    );
    let number = kit
        .run(|b| async move { b.safety_number(&ALICE.into()).await })
        .expect("asks")
        .expect("has one");
    assert_eq!(number.trust, IdentityTrust::Verified);
    assert_eq!(number.qr, Some(vec![1, 2]));
    kit.run(|b| async move { b.verify_identity(&ALICE.into(), "12345 67890").await })
        .expect("verifies");
    assert_eq!(
        kit.fake.last("trust")["verifiedSafetyNumber"],
        "12345 67890"
    );
    kit.run(|b| async move { b.approve_identity(&ALICE.into()).await })
        .expect("approves");
    assert_eq!(kit.fake.last("trust")["trustAllKnownKeys"], true);
    kit.fake.on("listIdentities", json!([]));
    let none = kit
        .run(|b| async move { b.safety_number(&ALICE.into()).await })
        .expect("asks");
    assert_eq!(none, None);
}

#[test]
fn the_profile_picture_just_set_shows_at_once() {
    let mut kit = ready();
    let update = |avatar| ProfileUpdate {
        given_name: "Sam".into(),
        family_name: String::new(),
        about: String::new(),
        about_emoji: String::new(),
        avatar,
    };
    let picture = Media {
        content_type: "image/png".into(),
        bytes: Arc::from(vec![1_u8]),
    };
    let set = update(AvatarChange::Set(picture.clone()));
    let first = kit
        .run(|b| async move { b.update_profile(set).await })
        .expect("updates");
    let who = snowdrop_domain::avatar::AvatarRef::Contact(ME.into());
    assert_eq!(kit.backend.known_avatar(&who), Some(Some(picture)));
    let remove = update(AvatarChange::Remove);
    let second = kit
        .run(|b| async move { b.update_profile(remove).await })
        .expect("updates");
    assert_eq!(kit.backend.known_avatar(&who), Some(None));
    assert!(second.avatar_version > first.avatar_version);
}

#[test]
fn phone_settings_are_read_and_only_what_changes_is_written() {
    let mut kit = ready();
    kit.fake
        .on("getConfiguration", json!({ "readReceipts": true }));
    let settings = kit
        .run(|b| async move { b.phone_privacy().await })
        .expect("reads");
    assert_eq!(
        (settings.read_receipts, settings.link_previews),
        (Some(true), None)
    );
    let none = PhonePrivacyChange::default();
    kit.run(|b| async move { b.update_phone_privacy(none).await })
        .expect("nothing");
    assert_eq!(kit.fake.count("updateConfiguration"), 0);
    let change = PhonePrivacyChange {
        link_previews: Some(false),
        ..none
    };
    kit.run(|b| async move { b.update_phone_privacy(change).await })
        .expect("writes");
    assert_eq!(
        kit.fake.last("updateConfiguration"),
        json!({ "account": ME, "linkPreviews": false })
    );
}

#[test]
fn linking_names_the_account_and_says_when_history_did_not_come() {
    let mut kit = kit();
    kit.fake
        .on("startLink", json!({ "deviceLinkUri": "sgnl://x" }));
    let uri = kit
        .run(|b| async move { b.start_link().await })
        .expect("starts");
    assert_eq!(uri, "sgnl://x");
    assert_eq!(kit.fake.last("startLink"), Value::Null);
    kit.fake.on(
        "finishLink",
        json!({ "number": MY_NUMBER, "aci": ME, "historyTransfer": "FAILED" }),
    );
    let linked = kit
        .run(|b| async move { b.finish_link("sgnl://x", "Desk").await })
        .expect("links");
    assert_eq!(linked.account.as_str(), ME);
    assert!(linked.history_warning.is_some());
    assert_eq!(kit.selected.borrow().as_slice(), [ME]);
    kit.fake.reply("finishLink", Reply::Never);
    let error = kit
        .run(|b| async move { b.finish_link("sgnl://x", "Desk").await })
        .expect_err("gives up");
    assert_eq!(
        (error.kind, error.outcome),
        (ErrorKind::Timeout, Outcome::MaybeSent)
    );
}

#[test]
fn linking_again_takes_only_the_same_account() {
    let fake = Fake {
        relink: Some(FakeRelink::default()),
        ..Fake::default()
    };
    defaults(&fake);
    fake.on("startLink", json!({ "deviceLinkUri": "sgnl://x" }));
    fake.on("finishLink", json!({ "number": "+15550122" }));
    let mut kit = kit_of(fake, Some(MY_NUMBER));
    assert!(kit.backend.can_relink());
    kit.run(|b| async move { b.start_relink().await })
        .expect("starts");
    let relink = |kit: &Kit| {
        kit.fake
            .relink
            .as_ref()
            .expect("set")
            .begun
            .borrow()
            .clone()
    };
    assert_eq!(relink(&kit), [MY_NUMBER]);
    let finish =
        |kit: &mut Kit| kit.run(|b| async move { b.finish_relink("sgnl://x", "Desk").await });
    let error = finish(&mut kit).expect_err("another account");
    assert_eq!(error.kind, ErrorKind::WrongAccount);
    assert!(kit.selected.borrow().is_empty());
    kit.fake
        .relink
        .as_ref()
        .expect("set")
        .same_account
        .set(true);
    finish(&mut kit).expect("the same one");
    assert_eq!(
        kit.selected.borrow().as_slice(),
        ["+15550122"],
        "its number changed"
    );

    let mut plain = fake::kit();
    assert!(!plain.backend.can_relink());
    plain
        .run(|b| async move { b.start_relink().await })
        .expect_err("cannot");
}

#[test]
fn a_send_stopped_by_changed_safety_numbers_says_whose() {
    let mut kit = ready();
    let failed =
        |who: &str, kind: &str| json!({ "type": kind, "recipientAddress": { "uuid": who } });
    let results = json!([
        failed(BOB, "IDENTITY_FAILURE"),
        failed(ME, "NETWORK_FAILURE"),
        failed(ALICE, "IDENTITY_FAILURE"),
        failed(BOB, "IDENTITY_FAILURE"),
    ]);
    kit.fake.reply(
        "send",
        Reply::Raw(json!({ "error": {
            "code": -1,
            "message": "Failed to send",
            "data": { "response": { "timestamp": 1, "results": results } },
        } })),
    );
    let error = send(&mut kit, hikers(), text_of("hi", Vec::new())).expect_err("reaches nobody");
    assert_eq!(error.kind, ErrorKind::SendFailed);
    assert_eq!(error.outcome, Outcome::NotSent);
    assert_eq!(error.untrusted, [BOB, ALICE].map(ContactId::from));
    kit.fake.reply("send", Reply::Error(-1, "no"));
    let error = send(&mut kit, hikers(), text_of("hi", Vec::new())).expect_err("fails");
    assert!(error.untrusted.is_empty());
}
