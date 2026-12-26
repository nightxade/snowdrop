//! What is on disk: nothing readable, nothing movable, nothing lost to a bad row or a bad moment.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use common::*;
use serde_json::json;
use snowdrop_domain::MessageId;
use snowdrop_domain::message_ops::{merge_duplicate, merge_outgoing_commit};
use snowdrop_history::{Batch, From, History, HistoryError, Key32, Scan, SentMedia};

/// Everything distinctive that must not be found in the files.
const SECRETS: [&str; 17] = [
    "launch-code-4815162342",
    "agent-smith-author",
    "secret-group-id",
    "+15550142",
    "mentioned-contact-77",
    "attachment-key-abc",
    "preview-caption-zzz",
    "emoji-content-key-q",
    "emoji-image-bytes-q",
    "nonce-qqq-111",
    "outbox-payload-words",
    "original-photo-bytes",
    "record-name-for-+15550177",
    "record-value-private",
    "tax-return-2025.pdf",
    "pinned",
    "media",
];

fn fill(h: &mut History) {
    let message = msg(
        "group:secret-group-id",
        "agent-smith-author",
        1,
        json!({
            "body": "launch-code-4815162342 \u{fffc}",
            "ranges": [{ "start": 23, "length": 1, "mentionId": "mentioned-contact-77" }],
            "attachments": [{ "id": "attachment-key-abc", "contentType": "image/png",
                "fileName": "tax-return-2025.pdf", "original": true }],
            "previews": [{ "url": "https://example.org", "title": "preview-caption-zzz" }],
            "pinned": true, "historyCursor": "c:1", "expiresAfterReadMs": 5,
        }),
    );
    let dm = text("dm:+15550142", "+15550142", 2, "hello");
    add(h, vec![dm]);
    let pending = msg(
        "group:secret-group-id",
        "me",
        3,
        json!({ "id": "pending:nonce-qqq-111" }),
    );
    let mut queued = entry("nonce-qqq-111", "group:secret-group-id", 4);
    queued.payload = b"outbox-payload-words".to_vec();
    h.stage_outgoing(&pending, &queued).unwrap();
    let media = [SentMedia {
        id: "attachment-key-abc".into(),
        data: b"original-photo-bytes".to_vec(),
    }];
    h.commit_outgoing("other", &message, merge_outgoing_commit, &media)
        .unwrap();
    h.set_read_cursor(&chat("group:secret-group-id"), seq(1.0))
        .unwrap();
    h.put_emoji_image("emoji-content-key-q", b"emoji-image-bytes-q")
        .unwrap();
    h.put_record("record-name-for-+15550177", "record-value-private")
        .unwrap();
}

fn file_bytes(path: &Path) -> Vec<u8> {
    let mut out = Vec::new();
    for suffix in ["", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        out.extend(fs::read(name).unwrap_or_default());
    }
    out
}

fn leaked(bytes: &[u8]) -> Vec<&'static str> {
    SECRETS
        .into_iter()
        .filter(|s| bytes.windows(s.len()).any(|w| w == s.as_bytes()))
        .collect()
}

#[test]
fn the_files_hold_no_name_body_or_mark_in_the_clear() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    fill(&mut h);
    assert_eq!(leaked(&file_bytes(&disk.path())), [""; 0], "while open");
    drop(h);
    assert_eq!(leaked(&file_bytes(&disk.path())), [""; 0], "after closing");
    // The test can see what it looks for.
    disk.exec("CREATE TABLE probe (x); ");
    disk.exec("INSERT INTO probe VALUES ('agent-smith-author')");
    assert_eq!(leaked(&file_bytes(&disk.path())), ["agent-smith-author"]);
}

#[cfg(unix)]
#[test]
fn the_database_and_its_side_files_are_the_owners_only() {
    use std::os::unix::fs::PermissionsExt;

    let disk = OnDisk::new();
    let mode = |suffix: &str| {
        let mut name = disk.path().into_os_string();
        name.push(suffix);
        fs::metadata(name).unwrap().permissions().mode() & 0o777
    };
    let mut h = disk.open();
    fill(&mut h);
    assert_eq!([mode(""), mode("-wal"), mode("-shm")], [0o600; 3]);
    drop(h);
    fs::set_permissions(disk.path(), fs::Permissions::from_mode(0o644)).unwrap();
    let _h = disk.open();
    assert_eq!(mode(""), 0o600);
}

#[test]
fn comes_back_after_reopening() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    fill(&mut h);
    let before = all(&mut h, "group:secret-group-id");
    drop(h);
    let mut h = disk.open();
    assert_eq!(all(&mut h, "group:secret-group-id"), before);
    assert_eq!(
        h.pinned(&chat("group:secret-group-id"), 5).unwrap().len(),
        1
    );
    assert_eq!(h.list_outbox().unwrap()[0].payload, b"outbox-payload-words");
    assert_eq!(h.records().unwrap().len(), 1);
    assert_eq!(h.skipped(), 0);
}

#[test]
fn refuses_a_newer_schema_and_leaves_it_alone() {
    let disk = OnDisk::new();
    drop(disk.open());
    disk.raw().pragma_update(None, "user_version", 99).unwrap();
    let before = fs::read(disk.path()).unwrap();
    let key = Key32::from_slice(&disk.key).unwrap();
    let result = History::open(disk.path(), &key);
    assert!(matches!(
        result,
        Err(HistoryError::NewerSchema { found: 99 })
    ));
    assert_eq!(fs::read(disk.path()).unwrap(), before);
}

#[test]
fn a_row_moved_to_another_place_does_not_open() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    add(&mut h, vec![text(A, "x", 1, "one"), text(B, "x", 2, "two")]);
    // Two bodies swapped.
    disk.raw()
        .execute_batch(
            "CREATE TEMP TABLE was AS SELECT seq, body FROM messages;
             UPDATE messages SET body = (SELECT body FROM was WHERE was.seq = 3 - messages.seq)",
        )
        .unwrap();
    assert!(all(&mut h, A).is_empty() && all(&mut h, B).is_empty());
    assert_eq!(h.skipped(), 2);
    assert_eq!(disk.rows("messages"), 2);

    let disk = OnDisk::new();
    let mut h = disk.open();
    add(&mut h, vec![text(A, "x", 1, "one"), text(B, "x", 2, "two")]);
    // A message moved into another chat's listing.
    disk.exec("UPDATE messages SET chat = (SELECT chat FROM messages WHERE seq = 2) WHERE seq = 1");
    assert_eq!(bodies(&all(&mut h, B)), ["two"]);
}

fn damaged() -> (OnDisk, History) {
    let disk = OnDisk::new();
    let mut h = disk.open();
    add(
        &mut h,
        vec![
            text(A, "a", 1, "first"),
            text(A, "b", 2, "bad"),
            text(A, "c", 3, "second"),
        ],
    );
    disk.exec("UPDATE messages SET body = zeroblob(48) WHERE seq = 2");
    (disk, h)
}

#[test]
fn one_bad_row_is_skipped_counted_and_kept() {
    let (disk, mut h) = damaged();
    assert_eq!(bodies(&all(&mut h, A)), ["first", "second"]);
    assert_eq!(h.skipped(), 1);
    assert_eq!(h.get(&id("b", 2)).unwrap(), None);
    assert_eq!(h.count(&chat(A)).unwrap(), 3);
    assert_eq!(disk.rows("messages"), 3);
}

#[test]
fn an_unreadable_row_never_blocks_writes_to_its_id() {
    let (disk, mut h) = damaged();
    assert!(h.update(&id("b", 2), |m| m).unwrap().is_none());
    let result = h.upsert(text(A, "b", 2, "new"), merge_duplicate).unwrap();
    assert!(result.created);
    assert_eq!(h.get(&id("b", 2)).unwrap().unwrap().body, "new");
    disk.exec("UPDATE messages SET body = zeroblob(48)");
    add(&mut h, vec![text(A, "b", 2, "again")]);
    assert_eq!(h.get(&id("b", 2)).unwrap().unwrap().body, "again");
    disk.exec("UPDATE messages SET body = zeroblob(48)");
    let pending = msg(A, "me", 9, json!({ "id": "pending:n1" }));
    h.stage_outgoing(&pending, &entry("n1", A, 1)).unwrap();
    let done = text(A, "b", 2, "sent");
    h.commit_outgoing("n1", &done, merge_outgoing_commit, &[])
        .unwrap();
    assert_eq!(h.get(&id("b", 2)).unwrap().unwrap().body, "sent");
    disk.exec("UPDATE messages SET body = zeroblob(48)");
    let rows = disk.rows("messages");
    h.delete(&id("b", 2)).unwrap();
    assert_eq!(disk.rows("messages"), rows - 1);
}

#[test]
fn purges_only_past_due_unreadable_rows_and_is_not_starved_by_them() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    let due = |sent_at, at| msg(A, "x", sent_at, json!({ "expiresAt": at }));
    add(&mut h, vec![due(1, 1), due(2, 2), due(3, 3), due(4, 900)]);
    disk.exec("UPDATE messages SET body = zeroblob(48)");
    put(&mut h, due(10, 10));
    assert_eq!(sent(&h.expired(100, 1).unwrap()), [10]);
    assert_eq!(disk.rows("messages"), 2);
    assert_eq!(h.next_expiry().unwrap(), Some(10));
    h.delete(&id("x", 10)).unwrap();
    assert_eq!(h.next_expiry().unwrap(), Some(900));
}

#[test]
fn pages_past_ties_on_the_expiry_time() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    add(
        &mut h,
        (1..=6)
            .map(|i| msg(A, "x", i, json!({ "expiresAt": 5 })))
            .collect(),
    );
    disk.exec("UPDATE messages SET body = zeroblob(48) WHERE seq IN (1, 3, 5)");
    let mut due = sent(&h.expired(100, 3).unwrap());
    due.sort_unstable();
    assert_eq!(due, [2, 4, 6]);
}

#[test]
fn a_bad_outbox_entry_is_skipped_and_kept() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    h.put_outbox(&entry("bad", A, 1)).unwrap();
    disk.exec("UPDATE outbox SET body = zeroblob(48)");
    h.put_outbox(&entry("good", A, 2)).unwrap();
    assert_eq!(h.list_outbox().unwrap(), [entry("good", A, 2)]);
    assert_eq!((disk.rows("outbox"), h.skipped()), (2, 1));
}

#[test]
fn a_wrong_key_is_refused_and_changes_nothing() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    fill(&mut h);
    let before = state(&mut h);
    drop(h);
    let bytes = fs::read(disk.path()).unwrap();
    let result = History::open(disk.path(), &Key32::random());
    assert!(matches!(result, Err(HistoryError::WrongKey)), "{result:?}");
    assert_eq!(fs::read(disk.path()).unwrap(), bytes);
    assert_eq!(state(&mut disk.open()), before);
}

#[test]
fn what_was_wiped_is_not_left_in_the_write_ahead_log() {
    let disk = OnDisk::new();
    let mut log = disk.path().as_os_str().to_owned();
    log.push("-wal");
    let log_size = || fs::metadata(&log).unwrap().len();
    let mut h = disk.open();
    fill(&mut h);
    assert!(log_size() > 0);
    h.delete_conversation(&chat("group:secret-group-id"))
        .unwrap();
    assert_eq!(log_size(), 0);
    fill(&mut h);
    h.clear_messages().unwrap();
    assert_eq!(log_size(), 0);
}

#[test]
fn an_unreadable_emoji_image_is_absent_and_replaced() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    h.put_emoji_image("k", b"one").unwrap();
    disk.exec("UPDATE emoji SET body = zeroblob(48)");
    assert_eq!(h.read_emoji_image("k").unwrap(), None);
    h.put_emoji_image("k", b"two").unwrap();
    assert_eq!(h.read_emoji_image("k").unwrap(), Some(b"two".to_vec()));
}

#[test]
fn an_unreadable_record_is_dropped() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    h.put_record("bad", "1").unwrap();
    disk.exec("UPDATE records SET body = zeroblob(48)");
    h.put_record("good", "2").unwrap();
    assert_eq!(h.records().unwrap(), [("good".into(), "2".into())]);
    assert_eq!((disk.rows("records"), h.skipped()), (1, 1));
}

#[test]
fn listing_pins_decrypts_no_other_row() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    add(
        &mut h,
        (1..=9)
            .map(|i| msg(A, "x", i, json!({ "pinned": i == 5 })))
            .collect(),
    );
    disk.exec("UPDATE messages SET body = zeroblob(48) WHERE seq <> 5");
    assert_eq!(sent(&h.pinned(&chat(A), 10).unwrap()), [5]);
    assert_eq!(h.skipped(), 0);
}

#[test]
fn a_listed_row_that_is_gone_is_left_out() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    add(
        &mut h,
        (1..=3)
            .map(|i| msg(A, "x", i, json!({ "pinned": true })))
            .collect(),
    );
    disk.exec("DELETE FROM messages WHERE seq = 2");
    assert_eq!(sent(&h.pinned(&chat(A), 10).unwrap()), [3, 1]);
}

#[test]
fn a_damaged_side_list_is_made_again_from_the_messages() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    add(&mut h, vec![msg(A, "x", 1, json!({ "pinned": true }))]);
    disk.exec("UPDATE side SET body = zeroblob(48)");
    assert_eq!(sent(&h.pinned(&chat(A), 10).unwrap()), [1]);
    put(&mut h, msg(A, "x", 2, json!({ "pinned": true })));
    let skipped = h.skipped();
    assert_eq!(sent(&h.pinned(&chat(A), 10).unwrap()), [2, 1]);
    assert_eq!(h.skipped(), skipped, "repaired once");
}

#[test]
fn a_write_that_fails_part_way_leaves_nothing() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    disk.exec("CREATE TRIGGER no_side BEFORE INSERT ON side BEGIN SELECT RAISE(ABORT, 'no'); END");
    let pinned = msg(
        A,
        "x",
        1,
        json!({ "pinned": true, "ranges": [{ "start": 0, "length": 1, "mentionId": "me" }] }),
    );
    let plain = text(A, "x", 2, "plain");
    assert!(h.upsert(pinned.clone(), merge_duplicate).is_err());
    let batch = vec![plain, pinned.clone()];
    assert!(h.upsert_many(batch, Batch::Newer, merge_duplicate).is_err());
    let pending = msg(A, "me", 3, json!({ "id": "pending:n", "pinned": true }));
    assert!(h.stage_outgoing(&pending, &entry("n", A, 1)).is_err());
    for table in ["messages", "mentions", "outbox"] {
        assert_eq!(disk.rows(table), 0, "{table}");
    }
    assert_eq!(h.allocate_seq().unwrap(), seq(1.0), "the sequence too");
}

/// The database and its log, as a power cut between two operations would leave them.
fn snapshot(disk: &OnDisk) -> OnDisk {
    let copy = OnDisk {
        dir: tempfile::tempdir().unwrap(),
        key: disk.key,
    };
    for suffix in ["", "-wal"] {
        let with = |p: std::path::PathBuf| {
            let mut name = p.into_os_string();
            name.push(suffix);
            name
        };
        if fs::exists(with(disk.path())).unwrap() {
            fs::copy(with(disk.path()), with(copy.path())).unwrap();
        }
    }
    copy
}

type Step = Box<dyn Fn(&mut History)>;

fn state(h: &mut History) -> String {
    let mut out = String::new();
    for c in [A, B] {
        let _ = write!(
            out,
            "{:?}{:?}{:?}{};",
            h.page(&chat(c), From::Oldest, 100).unwrap(),
            h.pinned(&chat(c), 100).unwrap(),
            h.media(
                &chat(c),
                snowdrop_domain::gallery::GalleryKind::Media,
                None,
                100,
                &mut Scan::default()
            )
            .unwrap(),
            h.count(&chat(c)).unwrap(),
        );
    }
    out + &format!(
        "{:?}{:?}{:?}{:?}",
        h.list_outbox().unwrap(),
        h.read_cursors().unwrap(),
        h.pending_history_timers().unwrap(),
        h.read_sent_media("p").unwrap()
    )
}

#[test]
fn a_copy_taken_between_operations_opens_and_is_consistent() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    let photo = json!({ "attachments": [{ "id": "p", "contentType": "image/png", "original": true }],
        "pinned": true });
    let steps: Vec<Step> = vec![
        Box::new(|h| {
            add(h, (1..=20).map(|i| text(A, "x", i, "body")).collect());
        }),
        Box::new(|h| {
            let pending = msg(B, "me", 1, json!({ "id": "pending:n" }));
            h.stage_outgoing(&pending, &entry("n", B, 1)).unwrap();
        }),
        Box::new(move |h| {
            let done = msg(B, "me", 30, photo.clone());
            let media = [SentMedia {
                id: "p".into(),
                data: vec![7; 20_000],
            }];
            h.commit_outgoing("n", &done, merge_outgoing_commit, &media)
                .unwrap();
        }),
        Box::new(|h| h.set_read_cursor(&chat(A), seq(4.0)).unwrap()),
        Box::new(|h| h.delete(&id("x", 7)).unwrap()),
        Box::new(|h| h.delete_conversation(&chat(A)).unwrap()),
        Box::new(|h| h.clear_messages().unwrap()),
    ];
    for (at, step) in steps.iter().enumerate() {
        step(&mut h);
        let copy = snapshot(&disk);
        let check: String = copy
            .raw()
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(check, "ok", "step {at}");
        let mut reopened = copy.open();
        assert_eq!(state(&mut reopened), state(&mut h), "step {at}");
        assert_eq!(reopened.skipped(), 0);
    }
}

#[test]
fn the_in_memory_history_takes_the_same_writes() {
    let mut h = History::in_memory().unwrap();
    fill(&mut h);
    assert!(
        h.get(&MessageId::pending("nonce-qqq-111"))
            .unwrap()
            .is_some()
    );
}
