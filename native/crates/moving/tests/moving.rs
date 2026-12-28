//! The storage in `golden/old` was written by the web app's own code in `WebKitGTK`
//! (`oracle/moving/make.py`), and `golden/found.json` is what that code reads there.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::Deserialize;
use snowdrop_crypto::Key32;
use snowdrop_domain::{ConversationId, Message, Seq};
use snowdrop_history::{From, History};
use snowdrop_moving::{Moved, MovingError, Old};

const CHANGE_LAYOUT: &str = "UPDATE IDBDatabaseInfo SET value = '9' WHERE key = 'DatabaseVersion'";

#[derive(Deserialize)]
struct Found {
    records: BTreeMap<String, String>,
    messages: Vec<Message>,
    cursors: BTreeMap<ConversationId, Seq>,
    original: Original,
    emoji: Emoji,
    waiting: Vec<String>,
}

#[derive(Deserialize)]
struct Original {
    id: String,
    length: usize,
}

#[derive(Deserialize)]
struct Emoji {
    key: String,
    image: String,
}

fn golden() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn found() -> Found {
    serde_json::from_slice(&fs::read(golden().join("found.json")).unwrap()).unwrap()
}

fn key(first: u8) -> Key32 {
    let bytes: Vec<u8> = (first..first + 32).collect();
    Key32::from_slice(&bytes).unwrap()
}

/// A copy, since `SQLite` puts files of its own beside a database.
fn old_storage() -> tempfile::TempDir {
    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let (from, to) = (entry.path(), to.join(entry.file_name()));
            if from.is_dir() {
                copy(&from, &to);
            } else {
                fs::copy(from, to).unwrap();
            }
        }
    }
    let folder = tempfile::tempdir().unwrap();
    copy(&golden().join("old"), folder.path());
    folder
}

fn database(folder: &Path) -> PathBuf {
    let origin = folder.join("databases/indexeddb/v1/tauri_localhost_0");
    let hash = fs::read_dir(origin).unwrap().next().unwrap().unwrap();
    hash.path().join("IndexedDB.sqlite3")
}

fn moved_from(folder: &Path, key: &Key32) -> (Moved, History) {
    let old = Old::open(folder, key).unwrap();
    let mut history = History::in_memory().unwrap();
    let moved = old.copy_history(&mut history, |_, _| {}).unwrap();
    (moved, history)
}

#[test]
fn the_records_are_there_by_name() {
    let folder = old_storage();
    let old = Old::open(folder.path(), &key(1)).unwrap();
    assert_eq!(old.records().unwrap(), found().records);
}

#[test]
fn the_history_is_the_same_message_for_message() {
    let (folder, found) = (old_storage(), found());
    let (moved, mut history) = moved_from(folder.path(), &key(1));
    assert_eq!(moved.messages, found.messages.len() as u64);
    assert!(moved.messages > 80);
    assert_eq!((moved.unreadable, moved.originals), (0, 1));
    assert_eq!(moved.waiting, found.waiting.len() as u64);

    // Each chat in the same order, with the same places: the read positions still fit.
    let mut chats: BTreeMap<ConversationId, Vec<Message>> = BTreeMap::new();
    for message in found.messages {
        chats
            .entry(message.conversation_id.clone())
            .or_default()
            .push(message);
    }
    assert!(chats.len() > 2);
    for (chat, messages) in chats {
        let stored = history.page(&chat, From::Newest, usize::MAX).unwrap();
        assert!(stored == messages, "{chat:?} is not the same");
    }
    assert_eq!(history.read_cursors().unwrap(), found.cursors);

    let original = history
        .read_sent_media(&found.original.id)
        .unwrap()
        .unwrap();
    assert_eq!(original.len(), found.original.length);
    assert_eq!(original[250..253], [250, 0, 1]);
    let emoji = history.read_emoji_image(&found.emoji.key).unwrap().unwrap();
    assert_eq!(emoji, found.emoji.image.as_bytes());
}

#[test]
fn it_is_told_how_far_it_is() {
    let folder = old_storage();
    let old = Old::open(folder.path(), &key(1)).unwrap();
    let mut told = Vec::new();
    let mut history = History::in_memory().unwrap();
    let moved = old.copy_history(&mut history, |done, total| told.push((done, total)));
    let all = moved.unwrap().messages;
    assert_eq!(told, [(all, all)]);
}

#[test]
fn nothing_in_the_old_folder_changes() {
    let folder = old_storage();
    let file = database(folder.path());
    let before = fs::read(&file).unwrap();
    moved_from(folder.path(), &key(1));
    assert!(fs::read(&file).unwrap() == before);
}

#[test]
fn what_is_only_in_the_log_of_the_database_counts() {
    let folder = old_storage();
    let file = database(folder.path());
    let db = Connection::open(&file).unwrap();
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    db.execute_batch(CHANGE_LAYOUT).unwrap();
    // As a web app leaves it that was ended: the file is the old one, and its log has the rest.
    let left = old_storage();
    for part in ["", "-wal"] {
        let name = format!("IndexedDB.sqlite3{part}");
        let to = database(left.path()).with_file_name(&name);
        fs::copy(file.with_file_name(&name), to).unwrap();
    }
    let refused = Old::open(left.path(), &key(1)).unwrap_err();
    assert!(matches!(refused, MovingError::Layout(version) if version == "9"));
}

#[test]
fn with_another_key_nothing_is_understood_and_nothing_is_made_up() {
    let folder = old_storage();
    let old = Old::open(folder.path(), &key(9)).unwrap();
    assert!(old.records().unwrap().is_empty());
    let (moved, _) = moved_from(folder.path(), &key(9));
    assert_eq!((moved.messages, moved.originals), (0, 0));
    assert!(moved.unreadable > 80);
}

#[test]
fn a_folder_without_storage_is_empty() {
    let folder = tempfile::tempdir().unwrap();
    let old = Old::open(folder.path(), &key(1)).unwrap();
    assert!(old.is_empty());
    assert!(old.records().unwrap().is_empty());
    assert_eq!(moved_from(folder.path(), &key(1)).0, Moved::default());
}

#[test]
fn another_layout_is_refused() {
    let folder = old_storage();
    let db = Connection::open(database(folder.path())).unwrap();
    db.execute_batch(CHANGE_LAYOUT).unwrap();
    drop(db);
    let refused = Old::open(folder.path(), &key(1)).unwrap_err();
    assert!(matches!(refused, MovingError::Layout(version) if version == "9"));
}
