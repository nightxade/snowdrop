//! Kept originals of sent images (sentMedia.test.ts, sentOriginalsFree.test.ts).
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use common::*;
use serde_json::json;
use snowdrop_domain::message_ops::{apply_delete, merge_duplicate, merge_outgoing_commit};
use snowdrop_domain::{Message, MessageId};
use snowdrop_history::{Batch, History, HistoryError, Progress, Scan, SentMedia, Usage};

const BYTES: [u8; 16] = [9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 11, 12, 13, 14, 15, 16];
const OLD: i64 = 10;
const NEW: i64 = 1000;
const CUTOFF: i64 = 500;

fn sent_images(chat: &str, sent_at: i64, ids: &[&str]) -> Message {
    let files: Vec<_> = ids
        .iter()
        .map(|id| json!({ "id": id, "contentType": "image/png", "original": true }))
        .collect();
    msg(
        chat,
        "me",
        sent_at,
        json!({ "status": "sent", "attachments": files }),
    )
}

fn copies(message: &Message) -> Vec<SentMedia> {
    message
        .attachments
        .iter()
        .filter(|a| a.original)
        .map(|a| SentMedia {
            id: a.id.clone(),
            data: BYTES.to_vec(),
        })
        .collect()
}

fn commit(h: &mut History, message: &Message) -> Message {
    h.commit_outgoing("n", message, merge_outgoing_commit, &copies(message))
        .unwrap()
        .message
}

fn has(h: &mut History, id: &str) -> bool {
    h.read_sent_media(id).unwrap().is_some()
}

fn usage(h: &mut History, older_than: Option<i64>) -> Usage {
    h.sent_originals_usage(older_than, &mut Scan::default())
        .unwrap()
}

fn drop_older(h: &mut History, older_than: i64) -> snowdrop_history::Dropped {
    h.drop_sent_originals(older_than, &mut Scan::default())
        .unwrap()
}

fn new() -> History {
    History::in_memory().unwrap()
}

#[test]
fn stores_the_original_with_the_committed_message() {
    let mut h = new();
    commit(&mut h, &sent_images(A, 1, &["local:1"]));
    assert_eq!(h.read_sent_media("local:1").unwrap(), Some(BYTES.to_vec()));
    assert_eq!(h.read_sent_media("local:other").unwrap(), None);
}

#[test]
fn removes_it_with_the_message_or_the_attachment() {
    let mut h = new();
    let message = commit(&mut h, &sent_images(A, 1, &["local:1"]));
    h.delete(&message.id).unwrap();
    assert!(!has(&mut h, "local:1"));

    let message = commit(&mut h, &sent_images(A, 2, &["local:2"]));
    h.update(&message.id, |mut m| {
        m.body = "edited".into();
        m
    })
    .unwrap();
    assert!(has(&mut h, "local:2"));
    h.update(&message.id, |mut m| {
        apply_delete(&mut m, None);
        m
    })
    .unwrap();
    assert!(!has(&mut h, "local:2"));

    let message = commit(&mut h, &sent_images(A, 3, &["local:3"]));
    let mut bare = message.clone();
    bare.attachments.clear();
    h.upsert(bare, |_, incoming| incoming).unwrap();
    assert!(!has(&mut h, "local:3"));

    let message = commit(&mut h, &sent_images(A, 4, &["local:4"]));
    let mut bare = message;
    bare.attachments.clear();
    h.upsert_many(vec![bare], Batch::Newer, |_, incoming| incoming)
        .unwrap();
    assert!(!has(&mut h, "local:4"));
}

#[test]
fn removes_a_chats_originals_with_it_and_all_on_clear() {
    let mut h = new();
    commit(&mut h, &sent_images(A, 1, &["local:1"]));
    commit(&mut h, &sent_images(B, 2, &["local:2"]));
    h.delete_conversation(&chat(A)).unwrap();
    assert!(!has(&mut h, "local:1"));
    assert!(has(&mut h, "local:2"));
    h.clear_messages().unwrap();
    assert!(!has(&mut h, "local:2"));
}

#[test]
fn a_discarded_send_or_a_plain_merge_keeps_nothing() {
    let mut h = new();
    h.discard_outgoing("n").unwrap();
    put(&mut h, sent_images(A, 3, &["local:3"]));
    assert!(!has(&mut h, "local:3"));
}

#[test]
fn makes_no_copy_for_a_message_already_deleted_for_everyone() {
    let mut h = new();
    let message = sent_images(A, 1, &["local:1"]);
    let mut deleted = message.clone();
    apply_delete(&mut deleted, None);
    h.upsert(deleted, merge_duplicate).unwrap();
    let stored = commit(&mut h, &message);
    assert!(stored.attachments.iter().all(|a| !a.original));
    assert!(!has(&mut h, "local:1"));
}

#[test]
fn measures_all_or_only_the_older_originals() {
    let mut h = new();
    assert_eq!(usage(&mut h, None), Usage::default());
    commit(&mut h, &sent_images(A, OLD, &["local:1", "local:2"]));
    commit(&mut h, &sent_images(B, NEW, &["local:3"]));
    let all = usage(&mut h, None);
    assert_eq!(all.photos, 3);
    assert!(all.bytes >= 3 * BYTES.len() as u64);
    let older = usage(&mut h, Some(CUTOFF));
    assert_eq!(older.photos, 2);
    assert!(older.bytes < all.bytes);
    assert_eq!(usage(&mut h, Some(i64::MAX)), all);
    assert_eq!(usage(&mut h, Some(1)), Usage::default());
}

#[test]
fn reports_progress_and_can_be_cancelled() {
    let mut h = new();
    commit(&mut h, &sent_images(A, OLD, &["local:1"]));
    let mut progress = Vec::new();
    let mut scan = Scan::default().on_progress(|p| {
        if let Progress::Scanned { done, total } = p {
            progress.push((done, total));
        }
    });
    h.sent_originals_usage(Some(CUTOFF), &mut scan).unwrap();
    drop(scan);
    assert_eq!(progress, [(1, 1)]);
    let mut stopped = Scan::new(Arc::new(AtomicBool::new(true)));
    let measured = h.sent_originals_usage(Some(CUTOFF), &mut stopped);
    assert!(matches!(measured, Err(HistoryError::Cancelled)));
    let dropped = h.drop_sent_originals(CUTOFF, &mut stopped);
    assert!(matches!(dropped, Err(HistoryError::Cancelled)));
    assert!(has(&mut h, "local:1"));
}

#[test]
fn drops_older_originals_and_their_flags_only() {
    let mut h = new();
    let old_a = commit(&mut h, &sent_images(A, OLD, &["local:1"]));
    let old_b = commit(&mut h, &sent_images(B, OLD + 1, &["local:2"]));
    let fresh = commit(&mut h, &sent_images(A, NEW, &["local:3"]));
    let before = usage(&mut h, Some(CUTOFF));
    let seq_before = old_a.seq;
    let dropped = drop_older(&mut h, CUTOFF);
    assert_eq!(dropped.usage, before);
    let mut ids = dropped.attachment_ids;
    ids.sort();
    assert_eq!(ids, ["local:1", "local:2"]);
    assert!(!has(&mut h, "local:1") && !has(&mut h, "local:2"));
    for m in [&old_a, &old_b] {
        let stored = h.get(&m.id).unwrap().unwrap();
        assert_eq!(stored.attachments.len(), 1);
        assert!(!stored.attachments[0].original);
    }
    assert_eq!(h.get(&old_a.id).unwrap().unwrap().seq, seq_before);
    assert!(has(&mut h, "local:3"));
    assert!(h.get(&fresh.id).unwrap().unwrap().attachments[0].original);
    assert_eq!(
        drop_older(&mut h, CUTOFF),
        snowdrop_history::Dropped::default()
    );
    assert_eq!(drop_older(&mut h, i64::MAX).usage.photos, 1);
    assert_eq!(usage(&mut h, None), Usage::default());
}

#[test]
fn offers_photos_only_never_the_only_copy_of_a_file() {
    let mut h = new();
    let message = msg(
        A,
        "me",
        5,
        json!({ "attachments": [
            { "id": "v", "contentType": "audio/mpeg", "original": true },
            { "id": "s", "contentType": "image/svg+xml", "original": true },
            { "id": "p", "contentType": "IMAGE/PNG; q=1", "original": true },
            { "id": "f", "contentType": "text/plain" },
        ] }),
    );
    let stored = commit(&mut h, &message);
    assert_eq!(usage(&mut h, Some(i64::MAX)).photos, 1);
    assert_eq!(drop_older(&mut h, i64::MAX).attachment_ids, ["p"]);
    assert!(has(&mut h, "v") && has(&mut h, "s") && !has(&mut h, "p"));
    let flags: Vec<_> = h.get(&stored.id).unwrap().unwrap().attachments;
    assert_eq!(
        flags.iter().map(|a| a.original).collect::<Vec<_>>(),
        [true, true, false, false]
    );
}

#[test]
fn a_refused_copy_never_undoes_the_sent_message() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    // Stands in for a full disk: only the second, larger copy is refused.
    disk.exec(
        "CREATE TRIGGER refuse BEFORE INSERT ON originals WHEN length(NEW.body) > 100
         BEGIN SELECT RAISE(ABORT, 'full'); END",
    );
    let message = sent_images(A, 1, &["local:1", "local:2"]);
    let pending = msg(A, "me", 0, json!({ "id": "pending:n" }));
    h.stage_outgoing(&pending, &entry("n", A, 1)).unwrap();
    let mut media = copies(&message);
    media[0].data = vec![1; 500];
    let stored = h
        .commit_outgoing("n", &message, merge_outgoing_commit, &media)
        .unwrap()
        .message;
    let flags: Vec<_> = stored.attachments.iter().map(|a| a.original).collect();
    assert_eq!(flags, [false, true]);
    assert_eq!(h.get(&message.id).unwrap().unwrap(), stored);
    assert!(h.get(&MessageId::pending("n")).unwrap().is_none());
    assert!(h.list_outbox().unwrap().is_empty());
    assert!(!has(&mut h, "local:1") && has(&mut h, "local:2"));
}

#[test]
fn a_failed_delete_leaves_both_message_and_original() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    let message = commit(&mut h, &sent_images(A, 1, &["local:1"]));
    disk.exec(
        "CREATE TRIGGER keep BEFORE DELETE ON originals BEGIN SELECT RAISE(ABORT, 'no'); END",
    );
    assert!(h.delete(&message.id).is_err());
    assert!(h.get(&message.id).unwrap().is_some());
    assert!(has(&mut h, "local:1"));
    disk.exec("DROP TRIGGER keep");
    h.delete(&message.id).unwrap();
    assert!(!has(&mut h, "local:1"));
}

#[test]
fn skips_a_message_it_cannot_read_and_keeps_its_original() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    commit(&mut h, &sent_images(A, OLD, &["local:1"]));
    commit(&mut h, &sent_images(B, OLD + 1, &["local:2"]));
    disk.exec("UPDATE messages SET body = zeroblob(48) WHERE seq = 1");
    let dropped = drop_older(&mut h, CUTOFF);
    assert_eq!(dropped.usage.photos, 1);
    assert_eq!((disk.rows("messages"), disk.rows("originals")), (2, 1));
    assert!(h.skipped() > 0);
    assert_eq!(usage(&mut h, Some(CUTOFF)).photos, 0);
}
