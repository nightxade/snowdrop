//! The behaviour of the TypeScript repositories (`MessageRepository*.test.ts`, placing, `localUrls`,
//! `attachmentsInUse`, `emojiImages`).
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use common::*;
use serde_json::json;
use snowdrop_domain::gallery::GalleryKind;
use snowdrop_domain::message_ops::merge_duplicate;
use snowdrop_domain::{Message, MessageId, Seq};
use snowdrop_history::{Batch, From, History, HistoryError, Scan};

/// Thirty messages in chat a, one in chat b.
fn seeded() -> History {
    let mut h = History::in_memory().expect("opens");
    let thirty = (1..=30)
        .map(|i| {
            text(
                A,
                if i % 2 == 1 { "x" } else { "y" },
                i * 1000,
                &format!("a{i}"),
            )
        })
        .collect();
    add(&mut h, thirty);
    put(&mut h, text(B, "x", 15_500, "b1"));
    h
}

fn seqs(messages: &[Message]) -> Vec<f64> {
    messages
        .iter()
        .map(|m| m.seq.expect("stored").get())
        .collect()
}

#[test]
fn it_can_be_moved_to_a_worker_thread() {
    fn send<T: Send>() {}
    send::<History>();
}

#[test]
fn assigns_increasing_seqs_in_arrival_order_not_by_the_sender_clock() {
    let mut h = seeded();
    assert_eq!(
        seqs(&all(&mut h, A)),
        (1..=30).map(f64::from).collect::<Vec<_>>()
    );
    assert_eq!(
        h.get(&id("x", 15_500)).unwrap().unwrap().seq,
        Some(seq(31.0))
    );
    put(&mut h, text(A, "z", 5, "late"));
    assert_eq!(h.latest(&chat(A)).unwrap().unwrap().body, "late");
}

#[test]
fn pages_within_seq_bounds_in_ascending_order() {
    let mut h = seeded();
    let mut page = |from, limit| h.page(&chat(A), from, limit).unwrap();
    assert_eq!(
        bodies(&page(From::Newest, 5)),
        ["a26", "a27", "a28", "a29", "a30"]
    );
    assert_eq!(
        bodies(&page(From::Before(seq(26.0)), 5)),
        ["a21", "a22", "a23", "a24", "a25"]
    );
    assert_eq!(bodies(&page(From::Before(seq(3.0)), 5)), ["a1", "a2"]);
    assert_eq!(
        bodies(&page(From::After(seq(10.0)), 3)),
        ["a11", "a12", "a13"]
    );
    assert_eq!(bodies(&page(From::After(seq(29.0)), 3)), ["a30"]);
    assert_eq!(bodies(&h.page(&chat(B), From::Newest, 10).unwrap()), ["b1"]);
    assert_eq!(
        bodies(&h.list_after(&chat(A), seq(28.0)).unwrap()),
        ["a29", "a30"]
    );
    assert_eq!(h.count(&chat(A)).unwrap(), 30);
    h.delete(&id("x", 1000)).unwrap();
    assert_eq!(h.count(&chat(A)).unwrap(), 29);
}

#[test]
fn backfills_older_history_below_existing_seqs() {
    let mut h = seeded();
    let older = vec![text(A, "x", 1, "old1"), text(A, "x", 2, "old2")];
    h.upsert_many(older, Batch::Older, merge_duplicate).unwrap();
    let first = h.page(&chat(A), From::Oldest, 3).unwrap();
    assert_eq!(bodies(&first), ["old1", "old2", "a1"]);
    assert_eq!(seqs(&first), [-1.0, 0.0, 1.0]);
    put(&mut h, text(A, "x", 99_000, "new"));
    assert_eq!(h.latest(&chat(A)).unwrap().unwrap().body, "new");
}

#[test]
fn counts_a_duplicate_id_in_one_backfill_batch_once() {
    let mut h = seeded();
    let (one, two) = (text(A, "d", 1, "one"), text(A, "d", 2, "two"));
    let out = h
        .upsert_many(vec![one.clone(), one, two], Batch::Older, merge_duplicate)
        .unwrap()
        .messages;
    assert_eq!(seqs(&out), [-1.0, -1.0, 0.0]);
}

#[test]
fn folds_a_duplicate_id_in_one_batch_like_two_upserts() {
    let first = text(A, "x", 1, "one");
    let other = text(A, "x", 2, "other");
    let second = text(A, "x", 1, "two");
    let mut h = History::in_memory().unwrap();
    let out = add(&mut h, vec![first.clone(), other.clone(), second.clone()]);
    let mut one_by_one = History::in_memory().unwrap();
    put(&mut one_by_one, first);
    put(&mut one_by_one, other);
    let again = put(&mut one_by_one, second);
    assert_eq!(out[2], again);
    assert_eq!(out[2].seq, out[0].seq);
    assert_ne!(out[1].seq, out[0].seq);
}

#[test]
fn merges_duplicates_keeping_later_events_and_the_original_seq() {
    let mut h = seeded();
    h.update(&id("x", 1000), |mut m| {
        m.reactions =
            serde_json::from_value(json!([{ "emoji": "👍", "authorId": "y", "at": 1 }])).unwrap();
        m
    })
    .unwrap();
    let result = h.upsert(text(A, "x", 1000, "a1"), merge_duplicate).unwrap();
    assert!(!result.created);
    assert_eq!(result.message.reactions.len(), 1);
    assert_eq!(result.message.seq, Some(seq(1.0)));
    assert_eq!(h.count(&chat(A)).unwrap(), 30);
}

#[test]
fn honours_reserved_seqs_and_keeps_seq_and_id_on_update() {
    let mut h = seeded();
    let reserved = h.allocate_seq().unwrap();
    assert_eq!(reserved, seq(32.0));
    let mut m = text(A, "me", 1, "reserved");
    m.seq = Some(reserved);
    put(&mut h, m);
    assert_eq!(h.latest(&chat(A)).unwrap().unwrap().body, "reserved");
    let updated = h
        .update(&id("me", 1), |mut m| {
            m.body = "edited".into();
            m.seq = Some(seq(999.0));
            m.id = MessageId::pending("elsewhere");
            m
        })
        .unwrap()
        .unwrap();
    assert_eq!(updated.seq, Some(reserved));
    assert_eq!(updated.id, id("me", 1));
    assert!(h.update(&id("x", 999), |m| m).unwrap().is_none());
}

#[test]
fn moves_a_message_to_the_chat_its_update_names() {
    let mut h = seeded();
    add(
        &mut h,
        vec![text("group:t", "m", 1, "t1"), text("group:t", "m", 2, "t2")],
    );
    h.update(&id("x", 1000), |mut m| {
        m.conversation_id = chat("group:t");
        m
    })
    .unwrap();
    assert_eq!(h.count(&chat(A)).unwrap(), 29);
    assert_eq!(bodies(&all(&mut h, "group:t")), ["a1", "t1", "t2"]);
    assert!(!bodies(&all(&mut h, A)).contains(&"a1"));
}

#[test]
fn keeps_a_poll_and_its_votes_through_a_redelivery() {
    let mut h = History::in_memory().unwrap();
    let poll = json!({ "question": "Where to eat?", "options": ["Pizza", "Ramen"],
        "allowMultiple": true, "ended": true,
        "votes": [{ "voterId": "x", "optionIndexes": [0, 1], "voteCount": 2, "at": 5 }] });
    let first = msg(A, "p", 99, json!({ "poll": poll }));
    put(&mut h, first.clone());
    assert_eq!(h.get(&first.id).unwrap().unwrap().poll, first.poll);
    h.update(&first.id, |mut m| {
        let votes = &mut m.poll.as_mut().unwrap().votes;
        votes.push(
            serde_json::from_value(
                json!({ "voterId": "y", "optionIndexes": [1], "voteCount": 1, "at": 6 }),
            )
            .unwrap(),
        );
        m
    })
    .unwrap();
    let mut again = first;
    let p = again.poll.as_mut().unwrap();
    p.ended = false;
    p.votes.clear();
    let merged = put(&mut h, again).poll.unwrap();
    assert_eq!(merged.votes.len(), 2);
    assert!(merged.ended);
}

#[test]
fn finds_mentions_newest_first() {
    let mut h = seeded();
    let mention = |sent_at| {
        msg(
            A,
            "y",
            sent_at,
            json!({ "body": "\u{fffc}",
            "ranges": [{ "start": 0, "length": 1, "mentionId": "me" }] }),
        )
    };
    put(&mut h, mention(500_000));
    put(&mut h, mention(600_000));
    let me = "me".into();
    let found = h.mentions(&me, None, 10).unwrap();
    assert_eq!(sent(&found), [600_000, 500_000]);
    assert_eq!(h.mentions(&me, found[0].seq, 10).unwrap().len(), 1);
    assert_eq!(h.mentions(&me, None, 1).unwrap().len(), 1);
    h.update(&found[0].id, |mut m| {
        m.deleted = true;
        m
    })
    .unwrap();
    assert_eq!(h.mentions(&me, None, 10).unwrap().len(), 1);
    // An edit that drops the mention drops it from the inbox.
    h.update(&found[1].id, |mut m| {
        m.ranges.clear();
        m
    })
    .unwrap();
    assert!(h.mentions(&me, None, 10).unwrap().is_empty());
}

#[test]
fn lists_expired_messages_soonest_first_and_the_earliest_expiry() {
    let mut h = seeded();
    assert_eq!(h.next_expiry().unwrap(), None);
    for (sent_at, at) in [(1, 300), (2, 100), (3, 200), (4, 9_000)] {
        put(&mut h, msg(A, "e", sent_at, json!({ "expiresAt": at })));
    }
    assert_eq!(h.next_expiry().unwrap(), Some(100));
    let due: Vec<_> = h
        .expired(1_000, 2)
        .unwrap()
        .iter()
        .map(|m| m.expires_at)
        .collect();
    assert_eq!(due, [Some(100), Some(200)]);
    assert_eq!(h.expired(1_000, 10).unwrap().len(), 3);
    assert!(h.expired(1_000, 0).unwrap().is_empty());
}

#[test]
fn finds_only_imported_timers_whose_deadline_is_unknown_oldest_first() {
    let mut h = History::in_memory().unwrap();
    let timer = |sent_at, at: f64, extra: serde_json::Value| {
        let mut fields =
            json!({ "historyCursor": "snapshot:3", "expiresAfterReadMs": 5000, "seq": at });
        for (k, v) in extra.as_object().unwrap() {
            fields[k] = v.clone();
        }
        msg(A, "timer", sent_at, fields)
    };
    put(&mut h, timer(1, 5000.0, json!({})));
    put(&mut h, timer(2, 4000.0, json!({})));
    put(&mut h, timer(3, 3000.0, json!({ "expiresAt": 6000 })));
    assert_eq!(sent(&h.pending_history_timers().unwrap()), [2, 1]);
}

#[test]
fn stages_commits_and_discards_outgoing_messages() {
    let mut h = seeded();
    let at = h.allocate_seq().unwrap();
    let pending = msg(
        A,
        "me",
        5,
        json!({ "id": "pending:n1", "nonce": "n1", "seq": at }),
    );
    h.stage_outgoing(&pending, &entry("n1", A, 1)).unwrap();
    assert!(h.get(&MessageId::pending("n1")).unwrap().is_some());
    assert_eq!(h.list_outbox().unwrap(), [entry("n1", A, 1)]);

    let done = msg(
        A,
        "me",
        777,
        json!({ "nonce": "n1", "seq": at, "status": "sent" }),
    );
    let result = h
        .commit_outgoing("n1", &done, merge_duplicate, &[])
        .unwrap();
    assert!(result.created);
    assert_eq!(
        (result.message.id, result.message.seq),
        (id("me", 777), Some(at))
    );
    assert!(h.get(&MessageId::pending("n1")).unwrap().is_none());
    assert!(h.list_outbox().unwrap().is_empty());
    assert_eq!(h.latest(&chat(A)).unwrap().unwrap().id, id("me", 777));

    let second = msg(A, "me", 6, json!({ "id": "pending:n2", "nonce": "n2" }));
    h.stage_outgoing(&second, &entry("n2", A, 2)).unwrap();
    h.discard_outgoing("n2").unwrap();
    assert!(h.get(&MessageId::pending("n2")).unwrap().is_none());
    assert!(h.list_outbox().unwrap().is_empty());
}

#[test]
fn keeps_the_outbox_and_read_cursors_and_clears_the_history() {
    let mut h = seeded();
    h.put_outbox(&entry("n2", A, 2)).unwrap();
    h.put_outbox(&entry("n1", A, 1)).unwrap();
    assert_eq!(
        h.list_outbox().unwrap(),
        [entry("n1", A, 1), entry("n2", A, 2)]
    );
    h.delete_outbox("n1").unwrap();
    assert_eq!(h.list_outbox().unwrap().len(), 1);
    h.set_read_cursor(&chat(A), seq(10.0)).unwrap();
    h.set_read_cursor(&chat(A), seq(12.5)).unwrap();
    assert_eq!(h.read_cursors().unwrap(), [(chat(A), seq(12.5))].into());
    h.put_record("settings", "{}").unwrap();
    h.clear_messages().unwrap();
    assert_eq!(h.count(&chat(A)).unwrap(), 0);
    assert!(h.read_cursors().unwrap().is_empty());
    assert!(h.list_outbox().unwrap().is_empty());
    assert_eq!(h.allocate_seq().unwrap(), seq(1.0));
    assert_eq!(h.records().unwrap().len(), 1, "records are not history");
}

#[test]
fn deletes_one_chat_and_nothing_of_another() {
    let mut h = seeded();
    put(&mut h, text(B, "z", 5, "keep"));
    h.set_read_cursor(&chat(A), seq(7.0)).unwrap();
    h.set_read_cursor(&chat(B), seq(3.0)).unwrap();
    for (nonce, in_chat) in [("qa", A), ("qb", B)] {
        let pending = msg(
            in_chat,
            "me",
            5,
            json!({ "id": format!("pending:{nonce}") }),
        );
        h.stage_outgoing(&pending, &entry(nonce, in_chat, 1))
            .unwrap();
    }
    let in_b = h.count(&chat(B)).unwrap();
    h.delete_conversation(&chat(A)).unwrap();
    assert_eq!(h.count(&chat(A)).unwrap(), 0);
    assert!(h.latest(&chat(A)).unwrap().is_none());
    assert!(h.get(&id("x", 1000)).unwrap().is_none());
    assert_eq!(h.read_cursors().unwrap(), [(chat(B), seq(3.0))].into());
    assert_eq!(h.count(&chat(B)).unwrap(), in_b);
    assert_eq!(h.list_outbox().unwrap(), [entry("qb", B, 1)]);
    assert!(h.get(&MessageId::pending("qb")).unwrap().is_some());
    h.delete_conversation(&chat(A)).unwrap();
    put(&mut h, text(A, "x", 9000, "again"));
    assert_eq!(h.count(&chat(A)).unwrap(), 1);
}

#[test]
fn skips_system_and_previewless_lines_for_the_sidebar() {
    let mut h = History::in_memory().unwrap();
    assert!(h.latest_real(&chat(A)).unwrap().is_none());
    put(&mut h, text(A, "x", 1, "real"));
    let lines = (2..80)
        .map(|i| msg(A, "s", i, json!({ "kind": "system", "previewless": i > 2 })))
        .collect();
    add(&mut h, lines);
    assert_eq!(h.latest_real(&chat(A)).unwrap().unwrap().body, "real");
    assert_eq!(h.latest_preview(&chat(A)).unwrap().unwrap().sent_at, 2);
    assert_eq!(h.latest(&chat(A)).unwrap().unwrap().sent_at, 79);
}

#[test]
fn a_long_body_is_cut_when_read_back() {
    let mut h = History::in_memory().unwrap();
    let long = format!("needle {}", "x".repeat(70_000));
    add(&mut h, vec![text(A, "a", 1, &long)]);
    assert_eq!(h.get(&id("a", 1)).unwrap().unwrap().body.len(), 64 * 1024);
    assert_eq!(h.latest(&chat(A)).unwrap().unwrap().body.len(), 64 * 1024);
}

// --- gallery ----------------------------------------------------------------

fn files(ids: &[(&str, &str)]) -> serde_json::Value {
    ids.iter()
        .map(|(id, kind)| json!({ "id": id, "contentType": kind }))
        .collect()
}

fn gallery() -> History {
    let mut h = History::in_memory().unwrap();
    let with = |chat, sent_at, fields| msg(chat, "a", sent_at, fields);
    let link = |url| json!({ "previews": [{ "url": url, "title": "t" }] });
    add(
        &mut h,
        vec![
            with(A, 1, json!({ "body": "plain" })),
            with(
                A,
                2,
                json!({ "attachments": files(&[("p1", "image/png")]) }),
            ),
            with(
                A,
                3,
                json!({ "attachments": files(&[("v1", "video/mp4")]) }),
            ),
            with(
                A,
                4,
                json!({ "attachments": files(&[("au1", "audio/mpeg")]) }),
            ),
            with(
                A,
                5,
                json!({ "attachments": files(&[("d1", "application/pdf"), ("p2", "image/jpeg")]) }),
            ),
            with(A, 6, link("https://example.com")),
            with(A, 7, link("javascript:alert(1)")),
            with(
                A,
                8,
                json!({ "attachments": files(&[("gone", "image/png")]), "deleted": true }),
            ),
            with(
                A,
                9,
                json!({ "attachments": files(&[("sys", "image/png")]), "kind": "system" }),
            ),
            with(
                B,
                10,
                json!({ "attachments": files(&[("other", "image/png")]) }),
            ),
        ],
    );
    h
}

fn tab(h: &mut History, kind: GalleryKind, before: Option<f64>, limit: usize) -> Vec<Message> {
    h.media(&chat(A), kind, before.map(seq), limit, &mut Scan::default())
        .unwrap()
}

#[test]
fn sorts_a_chat_into_gallery_tabs_newest_first() {
    let mut h = gallery();
    assert_eq!(sent(&tab(&mut h, GalleryKind::Media, None, 50)), [5, 3, 2]);
    assert_eq!(sent(&tab(&mut h, GalleryKind::Audio, None, 50)), [4]);
    assert_eq!(sent(&tab(&mut h, GalleryKind::Files, None, 50)), [5]);
    assert_eq!(sent(&tab(&mut h, GalleryKind::Links, None, 50)), [6]);
}

#[test]
fn pages_a_gallery_tab_with_before() {
    let mut h = gallery();
    let first = tab(&mut h, GalleryKind::Media, None, 2);
    assert_eq!(sent(&first), [5, 3]);
    let second = tab(&mut h, GalleryKind::Media, first[1].seq.map(Seq::get), 2);
    assert_eq!(sent(&second), [2]);
    let third = tab(&mut h, GalleryKind::Media, second[0].seq.map(Seq::get), 2);
    assert!(third.is_empty());
    assert!(tab(&mut h, GalleryKind::Media, None, 0).is_empty());
}

#[test]
fn a_cancelled_gallery_query_says_so() {
    let mut h = gallery();
    let mut scan = Scan::new(Arc::new(AtomicBool::new(true)));
    let result = h.media(&chat(A), GalleryKind::Media, None, 5, &mut scan);
    assert!(matches!(result, Err(HistoryError::Cancelled)));
}

// --- pins and the side sets ---------------------------------------------------

/// What reading the whole chat says each list should hold.
fn check_lists(h: &mut History, in_chat: &str) {
    let mut newest = all(h, in_chat);
    newest.reverse();
    let pinned: Vec<_> = newest
        .iter()
        .filter(|m| m.pinned == Some(true) && !m.deleted)
        .map(|m| m.id.clone())
        .collect();
    let got: Vec<_> = h
        .pinned(&chat(in_chat), 1000)
        .unwrap()
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(got, pinned);
    for kind in [
        GalleryKind::Media,
        GalleryKind::Audio,
        GalleryKind::Files,
        GalleryKind::Links,
    ] {
        let want: Vec<_> = newest
            .iter()
            .filter(|m| snowdrop_domain::gallery::has_gallery_items(m, kind))
            .map(|m| m.id.clone())
            .collect();
        let got: Vec<_> = h
            .media(&chat(in_chat), kind, None, 1000, &mut Scan::default())
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(got, want, "{kind:?}");
    }
}

#[test]
fn lists_follow_every_write() {
    let mut h = History::in_memory().unwrap();
    let one = |chat, sent_at, kind: &str, pinned: bool| {
        msg(
            chat,
            "a",
            sent_at,
            json!({ "attachments": files(&[(&format!("att{sent_at}"), kind)]), "pinned": pinned }),
        )
    };
    let out = add(
        &mut h,
        vec![
            one(A, 1, "image/png", true),
            one(A, 2, "video/mp4", false),
            one(A, 3, "audio/mpeg", false),
            one(A, 4, "application/pdf", false),
            msg(
                A,
                "a",
                5,
                json!({ "previews": [{ "url": "https://example.com" }], "pinned": true }),
            ),
            one(B, 6, "image/png", true),
        ],
    );
    let timer = json!({ "historyCursor": "c", "expiresAfterReadMs": 5000 });
    put(&mut h, msg(A, "a", 7, timer));
    let change = |h: &mut History, at: usize, f: fn(&mut Message)| {
        h.update(&out[at].id, |mut m| {
            f(&mut m);
            m
        })
        .unwrap();
    };
    change(&mut h, 0, |m| m.pinned = Some(false));
    change(&mut h, 4, |m| m.deleted = true);
    change(&mut h, 1, |m| m.attachments.clear());
    change(&mut h, 2, |m| m.pinned = Some(true));
    change(&mut h, 5, |m| m.pinned = Some(false));
    h.delete(&out[3].id).unwrap();
    for c in [A, B] {
        check_lists(&mut h, c);
    }
    assert_eq!(sent(&h.pending_history_timers().unwrap()), [7]);
    assert_eq!(h.pinned(&chat(A), 0).unwrap().len(), 0);

    // A commit moves the pending row's place in the lists to the real id.
    let pending = msg(
        A,
        "me",
        8,
        json!({ "id": "pending:n1", "attachments": files(&[("z", "image/png")]) }),
    );
    h.stage_outgoing(&pending, &entry("n1", A, 1)).unwrap();
    check_lists(&mut h, A);
    let mut done = pending;
    done.id = id("me", 8);
    h.commit_outgoing("n1", &done, merge_duplicate, &[])
        .unwrap();
    check_lists(&mut h, A);
    h.delete_conversation(&chat(A)).unwrap();
    assert!(h.pinned(&chat(A), 10).unwrap().is_empty());
    assert!(h.pending_history_timers().unwrap().is_empty());
}

#[test]
fn deleting_a_chat_keeps_the_other_chats_timers() {
    let mut h = History::in_memory().unwrap();
    let timer = json!({ "historyCursor": "c", "expiresAfterReadMs": 5000 });
    add(
        &mut h,
        vec![msg(A, "a", 1, timer.clone()), msg(B, "a", 2, timer)],
    );
    h.delete_conversation(&chat(A)).unwrap();
    assert_eq!(sent(&h.pending_history_timers().unwrap()), [2]);
}

// --- local URLs, attachments, emoji -----------------------------------------

#[test]
fn never_stores_a_blob_url() {
    let mut h = History::in_memory().unwrap();
    let message = msg(
        A,
        "a",
        1,
        json!({
            "attachments": [
                { "id": "a", "contentType": "audio/mpeg", "url": "blob:http://x/1" },
                { "id": "b", "contentType": "image/png", "url": "data:image/png;base64,AA==" },
            ],
            "previews": [{ "url": "https://e.com",
                "image": { "id": "p", "contentType": "image/png", "url": "blob:2" } }],
        }),
    );
    put(&mut h, message.clone());
    let pending = msg(
        A,
        "a",
        2,
        json!({ "id": "pending:n1",
            "attachments": [{ "id": "n1-0", "contentType": "audio/mpeg", "url": "blob:3" }] }),
    );
    h.stage_outgoing(&pending, &entry("n1", A, 1)).unwrap();
    let stored = h.get(&message.id).unwrap().unwrap();
    let urls: Vec<_> = stored
        .attachments
        .iter()
        .map(|a| a.url.as_deref())
        .collect();
    assert_eq!(urls, [None, Some("data:image/png;base64,AA==")]);
    assert_eq!(
        stored.previews.unwrap()[0].image.as_ref().unwrap().url,
        None
    );
    let row = h.get(&pending.id).unwrap().unwrap();
    assert_eq!(row.attachments[0].url, None);
}

#[test]
fn says_which_attachment_ids_are_still_shown() {
    let mut h = History::in_memory().unwrap();
    let att = |id: &str| json!({ "id": id, "contentType": "image/png" });
    add(
        &mut h,
        vec![
            msg(
                A,
                "a",
                1,
                json!({ "attachments": [att("one"), att("two")] }),
            ),
            msg(B, "a", 2, json!({ "attachments": [att("two")] })),
            msg(
                A,
                "a",
                3,
                json!({
                    "previews": [{ "url": "https://example.com", "image": att("preview") }],
                    "customEmoji": [{ "name": "party", "attachment": att("emoji") }],
                    "sticker": { "packId": "ab", "stickerId": 1,
                        "backupAttachment": att("sticker") },
                    "unshownAttachmentIds": ["thumb", "avatar"],
                }),
            ),
        ],
    );
    let set = |ids: &[&str]| ids.iter().map(|&i| i.to_owned()).collect::<BTreeSet<_>>();
    let shown = [
        "one", "two", "preview", "emoji", "sticker", "thumb", "avatar",
    ];
    let mut asked = set(&shown);
    asked.insert("nobody".into());
    let used = h.attachments_in_use(&asked, &mut Scan::default()).unwrap();
    assert_eq!(used, set(&shown));
    h.delete(&id("a", 1)).unwrap();
    let used = h
        .attachments_in_use(&set(&["one", "two"]), &mut Scan::default())
        .unwrap();
    assert_eq!(used, set(&["two"]));
    let mut cancelled = Scan::new(Arc::new(AtomicBool::new(true)));
    assert!(
        h.attachments_in_use(&BTreeSet::new(), &mut cancelled)
            .unwrap()
            .is_empty()
    );
    let result = h.attachments_in_use(&set(&["x"]), &mut cancelled);
    assert!(matches!(result, Err(HistoryError::Cancelled)));
}

#[test]
fn keeps_an_emoji_image_once_until_the_history_is_cleared() {
    let mut h = History::in_memory().unwrap();
    assert_eq!(h.read_emoji_image("k1").unwrap(), None);
    h.put_emoji_image("k1", b"first").unwrap();
    h.put_emoji_image("k1", b"other").unwrap();
    assert_eq!(h.read_emoji_image("k1").unwrap(), Some(b"first".to_vec()));
    assert_eq!(h.read_emoji_image("k2").unwrap(), None);
    h.delete_conversation(&chat(A)).unwrap();
    assert!(h.read_emoji_image("k1").unwrap().is_some());
    h.clear_messages().unwrap();
    assert_eq!(h.read_emoji_image("k1").unwrap(), None);
}

#[test]
fn keeps_records_by_key() {
    let mut h = History::in_memory().unwrap();
    assert!(h.records().unwrap().is_empty());
    h.put_record("spaces", "1").unwrap();
    h.put_record("drafts", "2").unwrap();
    h.put_record("spaces", "3").unwrap();
    let pair = |k: &str, v: &str| (k.to_owned(), v.to_owned());
    assert_eq!(
        h.records().unwrap(),
        [pair("drafts", "2"), pair("spaces", "3")]
    );
    h.remove_record("drafts").unwrap();
    h.remove_record("never-there").unwrap();
    assert_eq!(h.records().unwrap(), [pair("spaces", "3")]);
}

// --- backfill placed between what is stored ----------------------------------

fn at(sent_at: i64) -> Message {
    msg("dm:peer", "peer", sent_at, json!({}))
}

fn keep(existing: Message, _: Message) -> Message {
    existing
}

fn times(h: &mut History) -> Vec<i64> {
    sent(&all(h, "dm:peer"))
}

fn stored(times: &[i64]) -> History {
    let mut h = History::in_memory().unwrap();
    h.upsert_many(times.iter().copied().map(at).collect(), Batch::Newer, keep)
        .unwrap();
    h
}

fn backfill(h: &mut History, times: impl IntoIterator<Item = i64>) -> Vec<i64> {
    let batch = times.into_iter().map(at).collect();
    sent(&h.upsert_many(batch, Batch::Placed, keep).unwrap().placed)
}

#[test]
fn places_the_gap_between_stored_and_since_page_by_page() {
    let mut h = stored(&[1, 2, 3, 4, 30, 31]);
    let mut placed = backfill(&mut h, 20..=25);
    placed.extend(backfill(&mut h, 10..=19));
    placed.extend(backfill(&mut h, 2..=9));
    let want: Vec<i64> = (1..=25).chain([30, 31]).collect();
    assert_eq!(times(&mut h), want);
    placed.sort_unstable();
    assert_eq!(placed, (5..=25).collect::<Vec<_>>());
}

#[test]
fn placing_keeps_stored_seqs() {
    let mut h = stored(&[1, 2, 9]);
    let before = seqs(&all(&mut h, "dm:peer"));
    backfill(&mut h, [5]);
    let after = seqs(&all(&mut h, "dm:peer"));
    assert_eq!(
        [after[0], after[1], after[3]].map(f64::to_bits),
        [before[0], before[1], before[2]].map(f64::to_bits)
    );
    assert!(after[2] > after[1] && after[2] < after[3]);
}

#[test]
fn places_older_below_and_later_above() {
    let mut h = stored(&[10, 11]);
    assert_eq!(backfill(&mut h, [1, 2, 12]), [12]);
    h.upsert_many(vec![at(13)], Batch::Newer, keep).unwrap();
    assert_eq!(times(&mut h), [1, 2, 10, 11, 12, 13]);
}

#[test]
fn one_wrong_clock_pulls_nothing_else_out_of_place() {
    let mut h = stored(&[1, 2, 3, 999, 4, 30]);
    backfill(&mut h, [20]);
    assert_eq!(times(&mut h), [1, 2, 3, 999, 4, 20, 30]);
}

#[test]
fn an_older_batch_without_placing_goes_below() {
    let mut h = stored(&[1, 2]);
    h.upsert_many(vec![at(5)], Batch::Older, keep).unwrap();
    assert_eq!(times(&mut h), [5, 1, 2]);
}

#[test]
fn walks_back_past_one_page_to_place() {
    let mut h = stored(&(100..400).collect::<Vec<_>>());
    backfill(&mut h, [150]);
    let got = times(&mut h);
    assert_eq!(got.iter().filter(|&&t| t == 150).count(), 1);
    assert_eq!(got.len(), 300, "150 was already there");
    let mut h = stored(&(100..400).step_by(2).collect::<Vec<_>>());
    backfill(&mut h, [151]);
    let got = times(&mut h);
    let at_151 = got.iter().position(|&t| t == 151).unwrap();
    assert_eq!((got[at_151 - 1], got[at_151 + 1]), (150, 152));
}
