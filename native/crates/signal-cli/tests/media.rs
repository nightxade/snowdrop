//! Avatars, attachments, stickers and the imported history.

#![allow(
    clippy::needless_pass_by_value,
    reason = "fixtures read better by value"
)]

mod fake;

use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use fake::*;
use serde_json::{Value, json};
use snowdrop_core::ErrorKind;
use snowdrop_core::backend::*;
use snowdrop_domain::avatar::AvatarRef;
use snowdrop_domain::message::{Attachment, StickerContent};
use snowdrop_domain::{ContactId, ConversationId, MessageId};

fn png() -> String {
    STANDARD.encode(b"\x89PNG\r\n\x1a\nrest")
}

fn person(n: u8) -> (String, Value) {
    let id = format!("00000000-0000-4000-8000-0000000000{n:02}");
    let row = json!({ "uuid": id, "number": format!("+155501{n:02}"),
                      "profile": { "givenName": "P", "hasAvatar": true } });
    (id, row)
}

fn who(id: &str) -> AvatarRef {
    AvatarRef::Contact(ContactId::from(id))
}

fn with_people(count: u8) -> (Kit, Vec<String>) {
    let fake = Fake::default();
    defaults(&fake);
    let (ids, rows): (Vec<_>, Vec<_>) = (10..10 + count).map(person).unzip();
    fake.on("listContacts", Value::Array(rows));
    let mut kit = kit_of(fake, None);
    kit.connect().expect("connects");
    (kit, ids)
}

type Got = Rc<RefCell<Vec<(usize, bool)>>>;

fn ask(kit: &mut Kit, id: &str, n: usize, got: &Got) -> snowdrop_core::runtime::Task {
    let (backend, who, got) = (kit.backend.clone(), who(id), Rc::clone(got));
    let task = kit.time.runtime.spawn(async move {
        let answer = backend.avatar(&who).await;
        got.borrow_mut()
            .push((n, answer.is_ok_and(|a| a.is_some())));
    });
    kit.time.settle();
    task
}

#[test]
fn three_avatars_are_fetched_at_once_the_newest_wanted_first_and_each_once() {
    let (mut kit, ids) = with_people(6);
    let data = png();
    kit.fake.on_with("getAvatar", move |_| {
        Reply::After(100, Box::new(Reply::Result(json!({ "data": data }))))
    });
    let got: Got = Rc::default();
    let mut tasks: Vec<_> = (0..6)
        .map(|n| Some(ask(&mut kit, &ids[n], n, &got)))
        .collect();
    tasks.push(Some(ask(&mut kit, &ids[0], 6, &got)));
    assert_eq!(kit.fake.count("getAvatar"), 3, "three at a time, one each");
    // Nobody waits for the fifth any more: it is not asked for.
    tasks[4] = None;
    kit.pass(1);
    assert_eq!(kit.fake.most_open.get(), 3);
    let asked: Vec<Value> = kit.fake.params("getAvatar");
    let asked: Vec<&str> = asked.iter().filter_map(|p| p["profile"].as_str()).collect();
    assert_eq!(asked, [&ids[0], &ids[1], &ids[2], &ids[5], &ids[3]]);
    assert_eq!(got.borrow().len(), 6);
    assert!(got.borrow().iter().all(|g| g.1));
}

#[test]
fn a_missing_avatar_is_not_asked_for_again_for_a_while() {
    let (mut kit, ids) = with_people(1);
    kit.fake.reply("getAvatar", Reply::Error(-1, "no avatar"));
    let fetch = |kit: &mut Kit| {
        let who = who(&ids[0]);
        kit.run(|b| async move { b.avatar(&who).await })
    };
    assert_eq!(fetch(&mut kit).expect("none"), None);
    assert_eq!(fetch(&mut kit).expect("none"), None);
    assert_eq!(kit.fake.count("getAvatar"), 1);
    assert_eq!(kit.backend.known_avatar(&who(&ids[0])), Some(None));
    kit.pass(301);
    assert_eq!(kit.backend.known_avatar(&who(&ids[0])), None);
    kit.fake
        .reply("getAvatar", Reply::Fail(ErrorKind::Unreachable));
    fetch(&mut kit).expect_err("the daemon is down");
    fetch(&mut kit).expect_err("not remembered");
    assert_eq!(kit.fake.count("getAvatar"), 3);
    // Someone we know nothing of has none, without asking.
    assert_eq!(kit.backend.known_avatar(&who(BOB)), Some(None));
}

#[test]
fn a_contacts_own_photo_comes_before_the_profile_one() {
    let fake = Fake::default();
    defaults(&fake);
    fake.on(
        "listContacts",
        json!([{ "uuid": ALICE, "name": "Alice", "givenName": "Alice", "isContact": true,
                 "profile": { "hasAvatar": true } }]),
    );
    fake.reply("getAvatar", Reply::Error(-1, "none"));
    let mut kit = kit_of(fake, None);
    kit.connect().expect("connects");
    kit.run(|b| async move { b.avatar(&who(ALICE)).await })
        .expect("none");
    let asked = kit.fake.params("getAvatar");
    let keys: Vec<bool> = asked.iter().map(|p| p.get("contact").is_some()).collect();
    assert_eq!(keys.last(), Some(&false));
    let group = AvatarRef::Group(ConversationId::group(GROUP));
    kit.run(|b| async move { b.avatar(&group).await })
        .expect("none");
    assert_eq!(kit.fake.last("getAvatar")["groupId"], GROUP);
}

fn attachment(id: &str, size: u64) -> Attachment {
    Attachment {
        id: id.into(),
        content_type: "text/html".into(),
        size: Some(size),
        ..Attachment::default()
    }
}

fn get(kit: &mut Kit, id: &str, size: u64, fresh: bool) -> Result<Media, snowdrop_core::Error> {
    let file = attachment(id, size);
    let chat = ConversationId::group(GROUP);
    kit.run(|b| async move { b.attachment(&chat, &file, fresh).await })
}

#[test]
fn a_file_is_fetched_once_labelled_safely_and_again_when_asked_to() {
    let mut kit = connected();
    kit.fake.on(
        "getAttachment",
        json!({ "data": STANDARD.encode("<script>") }),
    );
    let media = get(&mut kit, "a1", 8, false).expect("downloads");
    assert_eq!(media.content_type, "application/octet-stream");
    assert_eq!(&*media.bytes, b"<script>");
    get(&mut kit, "a1", 8, false).expect("kept");
    assert_eq!(kit.fake.count("getAttachment"), 1);
    get(&mut kit, "a1", 8, true).expect("anew");
    assert_eq!(kit.fake.count("getAttachment"), 2);
    let error = get(&mut kit, "a2", 200_000_000, false).expect_err("too big");
    assert_eq!(error.kind, ErrorKind::TooLarge);
    assert_eq!(kit.fake.count("getAttachment"), 2);
}

#[test]
fn the_kept_files_stay_within_their_budget() {
    let mut kit = connected();
    let big = STANDARD.encode(vec![0_u8; 30 * 1024 * 1024]);
    kit.fake.on("getAttachment", json!({ "data": big }));
    for id in ["a", "b", "c"] {
        get(&mut kit, id, 1, false).expect("downloads");
    }
    get(&mut kit, "c", 1, false).expect("kept");
    get(&mut kit, "b", 1, false).expect("kept");
    assert_eq!(kit.fake.count("getAttachment"), 3);
    get(&mut kit, "a", 1, false).expect("the oldest went");
    assert_eq!(kit.fake.count("getAttachment"), 4);
}

#[test]
fn a_download_that_outlives_its_connection_is_not_handed_out() {
    let mut kit = connected();
    let data = png();
    kit.fake.on_with("getAttachment", move |_| {
        Reply::After(100, Box::new(Reply::Result(json!({ "data": data }))))
    });
    let (backend, got) = (kit.backend.clone(), Rc::new(RefCell::new(None)));
    let into = Rc::clone(&got);
    let task = kit.time.runtime.spawn(async move {
        let chat = ConversationId::group(GROUP);
        let answer = backend.attachment(&chat, &attachment("a1", 1), false).await;
        into.replace(Some(answer.map(|_| ()).map_err(|e| e.kind)));
    });
    kit.time.settle();
    kit.run(|b| async move { b.disconnect().await })
        .expect("disconnects");
    kit.pass(1);
    assert_eq!(*got.borrow(), Some(Err(ErrorKind::Aborted)));
    drop(task);
}

#[test]
fn the_phone_is_asked_for_a_file_in_its_chat() {
    let mut kit = connected();
    let message = MessageRef {
        author: ALICE.into(),
        sent_at: 5,
    };
    let chat = ConversationId::group(GROUP);
    let ids = ["a1".to_owned()];
    kit.run(|b| async move { b.request_backfill(&chat, &message, &ids).await })
        .expect("asks");
    let params = kit.fake.last("requestAttachmentBackfill");
    assert_eq!(params["groupId"], GROUP);
    assert_eq!(params["targetTimestamp"], "5");
    assert_eq!(params["attachmentIds"], json!(["a1"]));
}

fn sticker(backup: bool) -> StickerContent {
    StickerContent {
        pack_id: "ab12".into(),
        sticker_id: 1,
        emoji: None,
        url: None,
        backup_attachment: backup.then(|| attachment("h1", 1)),
    }
}

#[test]
fn an_unknown_sticker_pack_is_registered_and_tried_again() {
    let mut kit = connected();
    let data = png();
    let tries = Rc::new(std::cell::Cell::new(0));
    let seen = Rc::clone(&tries);
    kit.fake.on_with("getSticker", move |_| {
        seen.set(seen.get() + 1);
        if seen.get() < 3 {
            Reply::Error(-1, "Could not find sticker")
        } else {
            Reply::Result(json!({ "data": data }))
        }
    });
    let content = sticker(true);
    kit.run(|b| async move { b.sticker(&content, false).await })
        .expect("third time");
    assert_eq!(tries.get(), 3);
    assert_eq!(kit.fake.last("registerHistoryStickerPack")["id"], "h1");

    kit.fake.reply("getSticker", Reply::Error(-3, "first"));
    let content = StickerContent {
        sticker_id: 2,
        ..sticker(false)
    };
    let error = kit
        .run(|b| async move { b.sticker(&content, false).await })
        .expect_err("unknown");
    assert_eq!(error.kind, ErrorKind::Io);
    assert_eq!(kit.fake.count("getSticker"), 3 + 2);
}

#[test]
fn installed_packs_are_listed_fetching_those_not_downloaded_once() {
    let mut kit = connected();
    let one = json!([{ "id": 0, "emoji": "x" }]);
    kit.fake.on(
        "listStickerPacks",
        json!([
            { "packId": "bb", "installed": true, "title": "b", "stickers": one },
            { "packId": "aa", "installed": true, "title": "A", "stickers": one },
            { "packId": "cc", "installed": false, "title": "c", "stickers": one },
            { "packId": "dd", "installed": true, "title": "d", "stickers": [] },
        ]),
    );
    for _ in 0..2 {
        let packs = kit
            .run(|b| async move { b.sticker_packs().await })
            .expect("lists");
        let ids: Vec<&str> = packs.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["aa", "bb"]);
    }
    assert_eq!(kit.fake.count("getSticker"), 1);
    assert_eq!(kit.fake.count("listStickerPacks"), 3);
    let content = sticker(false);
    let error = kit
        .run(|b| async move { b.sticker_pack(&content).await })
        .expect_err("unknown");
    assert_eq!(error.kind, ErrorKind::User);
    let content = sticker(true);
    kit.run(|b| async move { b.install_sticker_pack(&content).await })
        .expect("installs");
    assert_eq!(kit.fake.last("installKnownStickerPack")["packId"], "ab12");
}

// The archive: one direct chat with Alice.

fn entry(cursor: u64, frame: Value) -> Value {
    json!({ "cursor": cursor.to_string(), "frame": frame })
}

fn recipients() -> Value {
    json!({
        "archiveId": "arch",
        "entries": [
            entry(1, json!({ "recipient": { "id": "1", "self": {} } })),
            entry(2, json!({ "recipient": { "id": "2", "contact": {
                "aci": STANDARD.encode(uuid_bytes(ALICE)), "profileGivenName": "Alice" } } })),
            entry(3, json!({ "chat": { "id": "9", "recipientId": "2" } })),
        ],
        "nextCursor": "3",
        "hasMore": false,
    })
}

fn uuid_bytes(id: &str) -> Vec<u8> {
    let hex: String = id.chars().filter(|c| *c != '-').collect();
    (0..16)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex"))
        .collect()
}

fn item(cursor: u64, outgoing: bool) -> Value {
    let direction = if outgoing { "outgoing" } else { "incoming" };
    let mut item = json!({
        "chatId": "9",
        "authorId": if outgoing { "1" } else { "2" },
        "dateSent": (1000 + cursor).to_string(),
        "standardMessage": { "text": { "body": format!("m{cursor}") } },
    });
    item[direction] = json!({});
    entry(cursor, json!({ "chatItem": item }))
}

/// Serves a chat of `count` messages, by page.
fn archive_of(count: u64) -> Kit {
    let fake = Fake::default();
    defaults(&fake);
    fake.on("getHistoryDirectory", recipients());
    fake.on_with("getHistoryChat", move |p| {
        let before = p["before"]
            .as_str()
            .map_or(count + 1, |b| b.parse().expect("number"));
        let limit = p["limit"].as_u64().expect("limit");
        let first = before.saturating_sub(limit).max(1);
        let entries: Vec<Value> = (first..before).map(|c| item(c, c == 2)).collect();
        Reply::Result(json!({
            "archiveId": "arch",
            "entries": entries,
            "nextCursor": first.to_string(),
            "hasMore": first > 1,
        }))
    });
    let mut kit = kit_of(fake, None);
    kit.connect().expect("connects");
    kit
}

fn page(
    kit: &mut Kit,
    before: Option<HistoryBoundary>,
    limit: usize,
) -> Result<HistoryPage, snowdrop_core::Error> {
    let chat = ConversationId::direct(&ALICE.into());
    let query = HistoryQuery { before, limit };
    kit.run(|b| async move { b.history(&chat, query).await })
}

fn bodies(page: &HistoryPage) -> Vec<&str> {
    page.messages.iter().map(|m| m.body.as_str()).collect()
}

#[test]
fn history_is_read_page_by_page_from_where_the_last_one_ended() {
    let mut kit = archive_of(5);
    let newest = page(&mut kit, None, 2).expect("reads");
    assert_eq!(bodies(&newest), ["m4", "m5"]);
    assert!(newest.has_more_before);
    let oldest = &newest.messages[0];
    let boundary = HistoryBoundary {
        cursor: oldest.history_cursor.clone(),
        id: oldest.id.clone(),
        sent_at: oldest.sent_at,
    };
    let older = page(&mut kit, Some(boundary.clone()), 10).expect("reads");
    assert_eq!(bodies(&older), ["m1", "m2", "m3"]);
    assert!(!older.has_more_before);
    // Without its cursor the message is looked for.
    let by_id = HistoryBoundary {
        cursor: None,
        ..boundary.clone()
    };
    assert_eq!(
        bodies(&page(&mut kit, Some(by_id), 10).expect("reads")),
        ["m1", "m2", "m3"]
    );
    let unknown = HistoryBoundary {
        cursor: None,
        id: MessageId::new(&ALICE.into(), 7),
        sent_at: 1003,
    };
    assert_eq!(
        bodies(&page(&mut kit, Some(unknown), 10).expect("reads")),
        ["m1", "m2"]
    );
    let other = HistoryBoundary {
        cursor: Some("old:4".into()),
        ..boundary
    };
    let error = page(&mut kit, Some(other), 2).expect_err("another archive");
    assert_eq!(error.kind, ErrorKind::InvalidResponse);
    assert_eq!(kit.fake.count("getHistoryDirectory"), 1, "opened once");
}

#[test]
fn chats_of_the_history_are_listed_by_their_newest_message() {
    let mut kit = archive_of(3);
    let chats = kit
        .run(|b| async move { b.conversations().await })
        .expect("lists");
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0].title, "Alice");
    assert_eq!(chats[0].last_activity_at, 1003);
    assert!(chats[0].history_has_messages);
    let contacts = kit
        .run(|b| async move { b.contacts().await })
        .expect("lists");
    assert_eq!(contacts.len(), 1);
    let chat = ConversationId::direct(&ALICE.into());
    let out = kit
        .run(|b| async move { b.archive_has_outgoing(&chat).await })
        .expect("asks");
    assert!(out);
    let id = kit
        .run(|b| async move { b.archive_id().await })
        .expect("asks");
    assert_eq!(id.as_deref(), Some("arch"));
}

#[test]
fn an_unreadable_history_still_lists_the_chats() {
    let mut kit = connected();
    kit.fake
        .reply("getHistoryDirectory", Reply::Error(-3, "locked"));
    kit.receive(text(ALICE, NOW, "hi"), "");
    let chats = kit
        .run(|b| async move { b.conversations().await })
        .expect("lists");
    assert!(chats[0].history_unreadable);
    // A failure to open is not kept.
    kit.fake
        .reply("getHistoryDirectory", Reply::Error(-32601, "no history"));
    let id = kit
        .run(|b| async move { b.archive_id().await })
        .expect("asks");
    assert_eq!(id, None);
}

#[test]
fn imported_messages_are_marked_read_and_read_again() {
    let mut kit = archive_of(3);
    let stored = page(&mut kit, None, 3).expect("reads").messages;
    let again = stored.clone();
    let reread = kit
        .run(|b| async move { b.reread_archive(&again).await })
        .expect("reads");
    assert_eq!(reread.len(), 3);
    let refs: Vec<ArchiveRef> = stored
        .iter()
        .take(2)
        .map(|m| ArchiveRef {
            id: m.id.clone(),
            cursor: m.history_cursor.clone().expect("has one"),
        })
        .collect();
    let states = json!([
        { "cursor": "1", "expiresAt": "5000", "unavailable": false },
        { "cursor": "2", "unavailable": true },
    ]);
    kit.fake.on("readHistory", states.clone());
    kit.fake.on("getHistoryReadState", states);
    let marked = refs.clone();
    let states = kit
        .run(|b| async move { b.mark_archive_read(&marked).await })
        .expect("marks");
    assert_eq!(states[0].expires_at, Some(5000));
    assert!(states[1].unavailable);
    assert_eq!(kit.fake.last("readHistory")["cursors"], json!(["1", "2"]));
    let asked = refs.clone();
    kit.run(|b| async move { b.archive_state(&asked).await })
        .expect("asks");
    assert_eq!(kit.fake.count("getHistoryReadState"), 1);
    let stale = vec![ArchiveRef {
        cursor: "old:1".into(),
        ..refs[0].clone()
    }];
    let error = kit
        .run(|b| async move { b.archive_state(&stale).await })
        .expect_err("changed");
    assert_eq!(error.kind, ErrorKind::Io);
}
