//! What no recording reaches: the cached directory, the archive's pages, limits too large to
//! record, files, and that nothing private prints.

#![allow(clippy::unwrap_used, reason = "a helper of a test fails on the spot")]

mod common;

use serde_json::{Value, json};
use snowdrop_core::backend::{Event, Features, FileData, OutgoingFile, OutgoingPreview};
use snowdrop_core::error::ErrorKind;
use snowdrop_domain::body_limit::MAX_BODY_BYTES;
use snowdrop_domain::message::MAX_BODY_RANGES;
use snowdrop_domain::{ContactId, ConversationId, Message};
use snowdrop_signal_cli::directory::{DIRECTORY_TTL_MS, Directory};
use snowdrop_signal_cli::history::{
    BackupDirectory, BackupItem, DirectoryLoad, DirectoryStep, HistoryFill, PAGE_SIZE,
    backup_message, boundary_cursor, chat_params, check_chat_page, has_outgoing, latest_message_at,
    parse_page, parse_read_states, read_params,
};
use snowdrop_signal_cli::identity::SelfIdentity;
use snowdrop_signal_cli::normalise::{AdapterEvent, Context, normalise_receive};
use snowdrop_signal_cli::peers::DirectPeers;
use snowdrop_signal_cli::sse::{SseItem, SseParser, backoff_delay, is_fatal_status};
use snowdrop_signal_cli::{capabilities, media, storage_keys, wire};

const SELF: &str = "f0000000-0000-4000-8000-000000000000";
const ALICE: &str = "a1111111-1111-4111-8111-111111111111";
const GROUP: &str = "Z3JvdXAtb25l";
const NOW: i64 = 1_790_000_000_000;

fn me() -> SelfIdentity {
    SelfIdentity::new(SELF, ["+15550000000"])
}

fn events(envelope: &Value) -> Vec<AdapterEvent> {
    let identity = me();
    let context = Context {
        identity: &identity,
        resolve_peer: &str::to_owned,
        name_of: &|_| None,
        now: NOW,
        skipped: &|_| {},
    };
    normalise_receive(&json!({ "envelope": envelope }), &context)
}

fn message(event: &AdapterEvent) -> &Message {
    match event {
        AdapterEvent::Event(Event::Message { message, .. }) => message,
        _ => panic!("not a message"),
    }
}

fn from_alice(data: &Value) -> Value {
    json!({ "sourceUuid": ALICE, "timestamp": NOW, "dataMessage": data })
}

#[test]
fn a_body_too_long_to_keep_is_cut_with_its_ranges_inside() {
    let long = "a".repeat(MAX_BODY_BYTES + 10);
    let styles = json!([{ "style": "BOLD", "start": MAX_BODY_BYTES - 1, "length": 9 }]);
    let data = json!({ "timestamp": NOW, "message": long, "textStyles": styles });
    let found = events(&from_alice(&data));
    let kept = message(&found[0]);
    assert!(kept.body.len() <= MAX_BODY_BYTES);
    assert!(
        kept.ranges
            .iter()
            .all(|r| r.start + r.length <= i64::try_from(MAX_BODY_BYTES).unwrap())
    );

    let edit = json!({
        "sourceUuid": ALICE, "timestamp": NOW,
        "editMessage": { "targetSentTimestamp": NOW - 1, "dataMessage": data },
    });
    let AdapterEvent::Event(Event::Edited(edit)) = &events(&edit)[0] else {
        panic!("not an edit");
    };
    assert!(edit.body.len() <= MAX_BODY_BYTES);
}

#[test]
fn only_so_many_ranges_are_kept_and_mentions_go_first() {
    let body = "x".repeat(2000);
    let styles: Vec<Value> = (0..MAX_BODY_RANGES)
        .map(|i| json!({ "style": "BOLD", "start": i, "length": 1 }))
        .collect();
    let data = json!({
        "timestamp": NOW, "message": body, "textStyles": styles,
        "mentions": [{ "uuid": ALICE, "start": 1999, "length": 1 }],
    });
    let found = events(&from_alice(&data));
    let ranges = &message(&found[0]).ranges;
    assert_eq!(ranges.len(), MAX_BODY_RANGES);
    assert!(ranges.last().is_some_and(|r| r.mention().is_some()));
}

#[test]
fn a_skipped_part_says_why_without_saying_who() {
    let identity = me();
    let reasons = std::cell::RefCell::new(Vec::new());
    let context = Context {
        identity: &identity,
        resolve_peer: &str::to_owned,
        name_of: &|_| None,
        now: NOW,
        skipped: &|why| reasons.borrow_mut().push(why),
    };
    for payload in [
        json!("nonsense"),
        json!({ "envelope": { "timestamp": 1 } }),
        json!({ "envelope": { "sourceUuid": ALICE, "timestamp": 1, "callMessage": {} } }),
    ] {
        assert!(normalise_receive(&payload, &context).is_empty());
    }
    assert_eq!(
        *reasons.borrow(),
        [
            "a malformed receive payload",
            "an envelope without a source",
            "a call message"
        ]
    );
}

#[test]
fn nothing_private_prints() {
    let data = json!({ "timestamp": NOW, "message": "the secret plan" });
    let found = events(&from_alice(&data));
    let mut peers = DirectPeers::default();
    peers.learn_pair(Some(ALICE), Some("+15550001111"));
    peers.touch(ALICE, NOW);
    let page = parse_page(&json!({
        "archiveId": "arc", "hasMore": false,
        "entries": [{ "cursor": "1", "frame": { "chatItem": data } }],
    }))
    .unwrap();
    let mut parser = SseParser::new("");
    let items = parser.feed(b"data: the secret plan\n\n:the secret plan\n");
    let contacts = wire::contacts(&json!([{ "uuid": ALICE, "name": "secret" }]));
    let printed = format!(
        "{found:?} {:?} {peers:?} {page:?} {items:?} {parser:?} {contacts:?} {:?}",
        me(),
        snowdrop_signal_cli::errors::RpcError::from_reply(-32603, "failed", Some(json!("secret"))),
    );
    for private in ["secret", ALICE, "+1555"] {
        assert!(!printed.contains(private), "{printed}");
    }
}

fn group_row(member: bool, name: &str) -> wire::Group {
    wire::group(&json!({
        "id": GROUP, "name": name, "isMember": member,
        "members": [{ "uuid": SELF }, { "uuid": ALICE, "isAdmin": true }],
    }))
    .unwrap()
}

#[test]
fn a_listing_never_overwrites_what_changed_after_it_was_asked_for() {
    let mut directory = Directory::default();
    let mut identity = me();
    let id = ConversationId::group(GROUP);
    let older = directory.begin_listing(NOW);
    let single = directory.begin_listing(NOW);
    let fetched = directory.apply_group(single, &group_row(true, "New"), &mut identity, None);
    assert_eq!(fetched.conversation.unwrap().title, "New");
    directory.apply_groups(older, &[group_row(true, "Old")], &mut identity, None);
    assert_eq!(directory.group(&id).unwrap().title, "New");
    // A group it lacks altogether is a new one, not a gone one.
    let older = directory.begin_listing(NOW);
    let kept = directory.group(&id).unwrap().clone();
    directory.set_group(kept);
    directory.apply_groups(older, &[], &mut identity, None);
    assert!(directory.group(&id).is_some());
    // And one unchanged since is gone.
    let later = directory.begin_listing(NOW);
    directory.apply_groups(later, &[], &mut identity, None);
    assert!(directory.group(&id).is_none());

    let alice = ContactId::from(ALICE);
    let older = directory.begin_listing(NOW);
    directory.set_dm_timer(&alice, 30);
    let row = wire::contacts(&json!([{ "uuid": ALICE, "messageExpirationTime": 60 }]));
    directory.apply_contacts(older, &row, &mut identity, None);
    assert_eq!(directory.dm_timer(&alice), 30);
    let later = directory.begin_listing(NOW);
    directory.apply_contacts(later, &row, &mut identity, None);
    assert_eq!(directory.dm_timer(&alice), 60);
}

#[test]
fn a_reply_from_before_a_reset_is_dropped() {
    let mut directory = Directory::default();
    let mut identity = me();
    let listing = directory.begin_listing(NOW);
    directory.reset();
    let fetched = directory.apply_group(listing, &group_row(true, "G"), &mut identity, None);
    assert!(fetched.conversation.is_none());
    let groups = directory.apply_groups(listing, &[group_row(true, "G")], &mut identity, None);
    assert!(groups.is_empty());
    let rows = wire::contacts(&json!([{ "uuid": ALICE }]));
    let changes = directory.apply_contacts(listing, &rows, &mut identity, None);
    assert!(changes.changed.is_empty() && directory.contacts().next().is_none());
}

#[test]
fn listed_data_is_fresh_for_a_while_and_changes_are_announced_once() {
    let mut directory = Directory::default();
    let mut identity = me();
    assert!(!directory.contacts_fresh(NOW));
    let rows = wire::contacts(&json!([{ "uuid": ALICE, "name": "Ana" }]));
    let listing = directory.begin_listing(NOW);
    assert_eq!(
        directory
            .apply_contacts(listing, &rows, &mut identity, None)
            .changed
            .len(),
        1
    );
    assert!(directory.contacts_fresh(NOW + DIRECTORY_TTL_MS));
    assert!(!directory.contacts_fresh(NOW + DIRECTORY_TTL_MS + 1));
    let again = directory.begin_listing(NOW);
    let changes = directory.apply_contacts(again, &rows, &mut identity, None);
    assert!(changes.changed.is_empty() && changes.new_pictures.is_empty());

    let photo = wire::contacts(&json!([
        { "uuid": ALICE, "name": "Ana", "profile": { "hasAvatar": true, "lastUpdateTimestamp": 5 } }
    ]));
    let listing = directory.begin_listing(NOW);
    let changes = directory.apply_contacts(listing, &photo, &mut identity, None);
    assert_eq!(changes.new_pictures, [ContactId::from(ALICE)]);
    let failed = directory.begin_listing(NOW);
    directory.contacts_failed(failed);
    assert!(!directory.contacts_fresh(NOW));
}

#[test]
fn a_group_we_left_stays_listed_and_one_we_never_joined_does_not() {
    let mut directory = Directory::default();
    let mut identity = me();
    let id = ConversationId::group(GROUP);
    let listing = directory.begin_listing(NOW);
    directory.apply_groups(listing, &[group_row(false, "G")], &mut identity, None);
    assert!(directory.group(&id).is_none());

    let listing = directory.begin_listing(NOW);
    directory.apply_groups(listing, &[group_row(true, "G")], &mut identity, None);
    let listing = directory.begin_listing(NOW);
    let fetched = directory.apply_group(listing, &group_row(false, "G"), &mut identity, None);
    assert!(fetched.conversation.unwrap().left);
    let stored = fetched.left_to_store.unwrap();
    assert_eq!(stored, format!("[\"{GROUP}\"]"));

    directory.reset();
    directory.load_left(Some(&stored));
    let listing = directory.begin_listing(NOW);
    directory.apply_groups(listing, &[group_row(false, "G")], &mut identity, None);
    let group = directory.group(&id).unwrap().clone();
    assert!(group.left);
    let left = directory.left_conversation(&group, &ContactId::from(SELF));
    assert_eq!(left.member_ids, [ContactId::from(ALICE)]);
}

#[test]
fn a_photo_set_here_is_shown_until_signal_cli_has_one() {
    let mut directory = Directory::default();
    let mut identity = me();
    let id = ConversationId::group(GROUP);
    assert!(
        directory
            .remember_group_avatar(&id, "data:a".to_owned())
            .is_none()
    );
    let listing = directory.begin_listing(NOW);
    directory.apply_groups(listing, &[group_row(true, "G")], &mut identity, None);
    assert_eq!(
        directory.group(&id).unwrap().avatar_url.as_deref(),
        Some("data:a")
    );
    let next = directory
        .remember_group_avatar(&id, "data:b".to_owned())
        .unwrap();
    assert_eq!(next.avatar_version, Some(2));
}

#[test]
fn one_reason_asks_for_a_refresh_once_in_a_while() {
    let mut directory = Directory::default();
    assert!(directory.wants_refresh(None, NOW) && directory.wants_refresh(None, NOW));
    assert!(directory.wants_refresh(Some("a"), NOW));
    assert!(!directory.wants_refresh(Some("a"), NOW + DIRECTORY_TTL_MS - 1));
    assert!(directory.wants_refresh(Some("a"), NOW + DIRECTORY_TTL_MS));
    // Past the limit the oldest is forgotten, so it may ask again.
    for i in 0..500 {
        directory.wants_refresh(Some(&i.to_string()), NOW + DIRECTORY_TTL_MS + 1);
    }
    assert!(directory.wants_refresh(Some("a"), NOW + DIRECTORY_TTL_MS + 2));
    assert!(!directory.wants_refresh(Some("499"), NOW + DIRECTORY_TTL_MS + 2));
}

fn item(chat: u32, sent: i64, extra: &Value) -> Value {
    let mut item = json!({
        "chatId": chat.to_string(), "authorId": "2", "dateSent": sent.to_string(),
        "standardMessage": { "text": { "body": "hi" } },
    });
    for (key, value) in extra.as_object().unwrap() {
        item[key] = value.clone();
    }
    item
}

fn frames() -> [Value; 2] {
    [
        json!({ "recipient": { "id": "2", "self": {} } }),
        json!({ "chat": { "id": "1", "recipientId": "2" } }),
    ]
}

fn page(archive: &str, more: bool, next: &str, entries: &[(u32, Value)]) -> Value {
    let entries: Vec<Value> = entries
        .iter()
        .map(|(cursor, frame)| json!({ "cursor": cursor.to_string(), "frame": frame }))
        .collect();
    json!({ "archiveId": archive, "hasMore": more, "nextCursor": next, "entries": entries })
}

fn load(value: &Value) -> snowdrop_core::error::Result<DirectoryStep> {
    DirectoryLoad::new(ContactId::from(SELF)).accept(&parse_page(value)?, &str::to_owned)
}

#[test]
fn the_directory_is_read_in_pages_of_one_archive() {
    let [recipient, chat] = frames();
    let first = DirectoryLoad::new(ContactId::from(SELF));
    assert_eq!(json!(first.params()), json!({ "limit": PAGE_SIZE }));
    let reply = parse_page(&page("arc", true, "1", &[(1, recipient.clone())])).unwrap();
    let Ok(DirectoryStep::More(next)) = first.accept(&reply, &str::to_owned) else {
        panic!("more to read");
    };
    assert_eq!(
        json!(next.params()),
        json!({ "limit": PAGE_SIZE, "archiveId": "arc", "after": "1" })
    );
    let changed = parse_page(&page("other", false, "2", &[(2, chat.clone())])).unwrap();
    assert!(next.accept(&changed, &str::to_owned).is_err());

    let whole = page("arc", false, "2", &[(1, recipient.clone()), (2, chat)]);
    let Ok(DirectoryStep::Done {
        archive_id,
        directory,
    }) = load(&whole)
    else {
        panic!("done");
    };
    assert_eq!(archive_id, "arc");
    assert_eq!(directory.conversations().unwrap().len(), 1);

    let none = json!({ "hasMore": false, "entries": [] });
    assert!(matches!(load(&none), Ok(DirectoryStep::Nothing)));
    for wrong in [
        json!({ "hasMore": true, "entries": [] }),
        page("arc", true, "1", &[]),
        page("arc", false, "9", &[(1, recipient.clone())]),
        page(
            "arc",
            false,
            "1",
            &[(2, recipient.clone()), (1, recipient.clone())],
        ),
        page("arc", false, "1", &[(1, json!({ "chatItem": {} }))]),
        json!({ "archiveId": "arc", "hasMore": false, "entries": [{ "cursor": "x" }] }),
        json!([]),
    ] {
        let found = load(&wrong);
        assert_eq!(
            found.err().map(|e| e.kind),
            Some(ErrorKind::InvalidResponse),
            "{wrong}"
        );
    }
}

#[test]
fn a_chat_page_must_be_of_the_chat_the_archive_and_the_range_asked_for() {
    let entry = |cursor, chat| (cursor, json!({ "chatItem": item(chat, NOW, &json!({})) }));
    let good = parse_page(&page("arc", false, "3", &[entry(3, 1), entry(4, 1)])).unwrap();
    assert!(check_chat_page(&good, "arc", "1", Some(5), 2).is_ok());
    assert!(check_chat_page(&good, "other", "1", None, 2).is_err());
    assert!(check_chat_page(&good, "arc", "2", None, 2).is_err());
    assert!(check_chat_page(&good, "arc", "1", Some(4), 2).is_err());
    assert!(check_chat_page(&good, "arc", "1", None, 1).is_err());
    let twice = parse_page(&page("arc", false, "3", &[entry(3, 1), entry(3, 1)])).unwrap();
    assert!(check_chat_page(&twice, "arc", "1", None, 2).is_err());
    let astray = parse_page(&page("arc", false, "4", &[entry(3, 1), entry(4, 1)])).unwrap();
    assert!(check_chat_page(&astray, "arc", "1", None, 2).is_err());

    assert_eq!(
        json!(chat_params("arc", "1", Some(5), 8).unwrap()),
        json!({ "archiveId": "arc", "chatId": "1", "before": "5", "limit": 8 })
    );
    assert!(chat_params("arc", "1", None, 0).is_err());
    assert!(chat_params("arc", "1", None, PAGE_SIZE + 1).is_err());
    assert_eq!(boundary_cursor("arc", "arc:17"), Some(17));
    assert_eq!(boundary_cursor("arc", "other:17"), None);
    assert_eq!(boundary_cursor("arc", "arc:x"), None);
}

#[test]
fn a_chat_is_ordered_by_its_newest_real_message() {
    let system = json!({ "updateMessage": {}, "outgoing": {} });
    let entries = [
        (
            1,
            json!({ "chatItem": item(1, NOW - 5, &json!({ "outgoing": {} })) }),
        ),
        (
            2,
            json!({ "chatItem": item(1, NOW - 3, &json!({ "incoming": {} })) }),
        ),
        (
            3,
            json!({ "chatItem": item(1, 0, &json!({ "incoming": {} })) }),
        ),
        (4, json!({ "chatItem": item(1, NOW, &system) })),
    ];
    let all = parse_page(&page("arc", false, "1", &entries)).unwrap();
    assert_eq!(latest_message_at(&all).unwrap(), Some(NOW - 3));
    assert!(has_outgoing(&all));
    let without = parse_page(&page("arc", false, "2", &entries[1..])).unwrap();
    assert!(!has_outgoing(&without));
    let only_system = parse_page(&page("arc", false, "4", &entries[3..])).unwrap();
    assert_eq!(latest_message_at(&only_system).unwrap(), None);
}

#[test]
fn a_page_of_history_is_filled_from_as_many_pages_as_it_takes() {
    let at = |sent| Message::new(ConversationId::default(), ContactId::from(ALICE), sent);
    let sent = |messages: &[Message]| messages.iter().map(|m| m.sent_at).collect::<Vec<_>>();
    let mut fill = HistoryFill::new(3, None).unwrap();
    assert!(fill.accept(vec![at(5), at(4)], true).is_none());
    assert!(fill.accept(Vec::new(), true).is_none());
    let page = fill.accept(vec![at(1), at(2)], false).unwrap();
    assert_eq!(sent(&page.messages), [2, 5, 4]);
    assert!(page.has_more_before);

    let mut fill = HistoryFill::new(5, Some(4)).unwrap();
    let page = fill
        .accept(vec![at(3), at(4), at(9), at(1)], false)
        .unwrap();
    assert_eq!(sent(&page.messages), [3, 1]);
    assert!(!page.has_more_before);
    assert!(HistoryFill::new(0, None).is_err());
}

#[test]
fn read_states_answer_exactly_what_was_asked() {
    assert_eq!(
        json!(read_params("arc", &[1, 2]).unwrap()),
        json!({ "archiveId": "arc", "cursors": ["1", "2"] })
    );
    for wrong in [&[][..], &[0], &[1, 1]] {
        assert!(read_params("arc", wrong).is_err());
    }
    let state = |cursor: &str| json!({ "cursor": cursor, "unavailable": false });
    let reply = json!([state("2"), { "cursor": "1", "unavailable": true, "expiresAt": "9" }]);
    let found = parse_read_states(&reply, &[1, 2]).unwrap();
    assert_eq!(found[1].expires_at, Some(9));
    for wrong in [
        json!([state("1")]),
        json!([state("1"), state("1")]),
        json!([state("1"), state("3")]),
        json!([state("1"), { "cursor": "2", "unavailable": false, "expiresAt": "18446744073709551615" }]),
        json!([state("1"), { "cursor": "2" }]),
    ] {
        assert!(parse_read_states(&wrong, &[1, 2]).is_err(), "{wrong}");
    }
}

#[test]
fn a_long_archived_message_is_cut() {
    let mut directory = BackupDirectory::new(ContactId::from(SELF));
    for frame in frames() {
        directory.add(&frame, &str::to_owned).unwrap();
    }
    let long = json!({
        "incoming": { "read": true },
        "standardMessage": { "text": { "body": "a".repeat(MAX_BODY_BYTES + 1) } },
    });
    let found = backup_message(&BackupItem {
        archive_id: "arc",
        cursor: "1",
        item: &item(1, NOW, &long),
        directory: &directory,
        now: NOW,
    });
    assert!(found.unwrap().unwrap().body.len() <= MAX_BODY_BYTES);
}

#[test]
fn a_stream_cut_off_loses_only_the_unfinished_event() {
    let mut parser = SseParser::new("");
    assert!(parser.feed(b"id: 7\ndata: partial").is_empty());
    parser.reset();
    assert_eq!(parser.last_event_id(), "7");
    let items = parser.feed("\u{feff}data: é\n\n".as_bytes());
    assert!(matches!(&items[..], [SseItem::Event(e)] if e.data == "é" && e.kind == "message"));
    // A character split between two reads is still one character.
    let mut parser = SseParser::new("");
    let bytes = "data: é\n\n".as_bytes();
    assert!(parser.feed(&bytes[..7]).is_empty());
    assert!(matches!(&parser.feed(&bytes[7..])[..], [SseItem::Event(e)] if e.data == "é"));

    assert_eq!(backoff_delay(0, 1000, 30_000, 0.0), 500);
    assert_eq!(backoff_delay(3, 1000, 30_000, 0.5), 6000);
    assert_eq!(backoff_delay(99, 1000, 30_000, 0.0), 15_000);
    assert!(
        [400, 401, 403, 404, 405, 421]
            .into_iter()
            .all(is_fatal_status)
    );
    assert!(![200, 429, 500, 503].into_iter().any(is_fatal_status));
}

#[test]
fn files_no_route_can_send_are_refused_with_words_for_the_user() {
    let said = |r: snowdrop_core::error::Result<()>| r.unwrap_err().detail;
    assert_eq!(said(media::check_outgoing("a", 0)), "\"a\" is empty.");
    assert_eq!(
        said(media::check_outgoing("a", 100 * 1024 * 1024 + 1)),
        "\"a\" is larger than 100 MB."
    );
    assert!(media::check_outgoing("a", 100 * 1024 * 1024).is_ok());
    assert!(media::check_inline("a", media::MAX_INLINE_BYTES, false).is_ok());
    assert!(media::check_inline("a", media::MAX_INLINE_BYTES + 1, true).is_ok());
    assert!(said(media::check_inline("a", media::MAX_INLINE_BYTES + 1, false)).contains("14 MB"));
}

#[test]
fn files_are_shown_only_as_media() {
    assert_eq!(
        media::attachment_media("text/html", "aGk=")
            .unwrap()
            .content_type,
        "application/octet-stream"
    );
    assert_eq!(media::safe_media_type(" IMAGE/PNG ; a=b"), "image/png");
    assert_eq!(
        media::attachment_media("image/png", "!").unwrap_err().kind,
        ErrorKind::InvalidResponse
    );
    assert!(media::avatar_media("PHN2Zz4=").is_none());
    assert_eq!(
        media::avatar_media("R0lGODlh").unwrap().content_type,
        "image/gif"
    );
    assert_eq!(
        media::sticker_media("iVBORw0KGgo=").unwrap().content_type,
        "image/png"
    );
    assert_eq!(
        media::sticker_media("aGk=").unwrap().content_type,
        "image/webp"
    );
}

#[test]
fn our_record_of_what_we_sent() {
    let file = OutgoingFile {
        name: "a.ogg".to_owned(),
        content_type: String::new(),
        data: FileData::Disk("a.ogg".into()),
        size: None,
        voice_note: true,
    };
    let record = media::outgoing_record(&file, "id".to_owned(), 3);
    assert_eq!(record.content_type, "application/octet-stream");
    assert_eq!((record.size, record.voice_note), (Some(3), true));

    let image = OutgoingFile {
        content_type: "image/png".to_owned(),
        ..file
    };
    let preview = OutgoingPreview {
        url: "https://example.com".to_owned(),
        title: String::new(),
        description: Some(String::new()),
        image: Some(image),
    };
    let (param, record) = media::encode_preview(&preview, Some(b"hi"), "p".to_owned()).unwrap();
    assert_eq!(param.title, preview.url);
    assert_eq!(
        (param.description, record.title, record.description),
        (None, None, None)
    );
    assert_eq!(
        param.image.as_deref(),
        Some("data:image/png;filename=preview;base64,aGk=")
    );
    assert_eq!(
        record.image.and_then(|i| i.url).as_deref(),
        Some("data:image/png;base64,aGk=")
    );
    for none in [Vec::new(), vec![0; media::MAX_PREVIEW_IMAGE_BYTES + 1]] {
        let (param, record) = media::encode_preview(&preview, Some(&none), "p".to_owned()).unwrap();
        assert!(param.image.is_none() && record.image.is_none());
    }
}

#[test]
fn what_is_stored_is_kept_apart_by_account() {
    assert_eq!(
        storage_keys::peers_storage_key("a"),
        "snowdrop.signal-cli.peers.a"
    );
    assert_eq!(
        storage_keys::left_groups_storage_key("a"),
        "snowdrop.signal-cli.left-groups.a"
    );
    assert_eq!(
        storage_keys::cursor_storage_key("sse", "a"),
        "snowdrop.signal-cli.cursor.sse.a"
    );
    // Upstream's signal-cli has none of the additions.
    let upstream = capabilities::features_for_version(Some("0.13.0"));
    assert_eq!(upstream, Features::default());
}

#[test]
fn of_two_chats_active_at_once_the_aci_keeps_the_pair() {
    let number = "+15550001111";
    let mut peers = DirectPeers::default();
    peers.touch(number, NOW);
    peers.touch(ALICE, NOW);
    peers.learn_pair(Some(ALICE), Some(number));
    assert_eq!(peers.resolve(number), ALICE);
    assert_eq!(peers.entries().collect::<Vec<_>>(), [(ALICE, NOW)]);
}
