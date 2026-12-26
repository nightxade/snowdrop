//! Made-up messages and histories for the tests.
#![allow(
    clippy::needless_pass_by_value,
    clippy::unwrap_used,
    reason = "made-up data in tests"
)]
#![allow(dead_code, reason = "each test binary uses its own part")]

use std::path::PathBuf;

use serde_json::{Value, json};
use snowdrop_domain::message_ops::merge_duplicate;
use snowdrop_domain::{ConversationId, Message, MessageId, Seq};
use snowdrop_history::{Batch, From, History, Key32, OutboxEntry};

pub const A: &str = "group:a";
pub const B: &str = "group:b";

pub fn chat(id: &str) -> ConversationId {
    ConversationId::parse(id).expect("a chat id")
}

pub fn seq(value: f64) -> Seq {
    Seq::new(value).expect("finite")
}

/// A message as a backend delivers it: no seq yet. `fields` are set over the defaults.
pub fn msg(chat: &str, author: &str, sent_at: i64, fields: Value) -> Message {
    let mut base = json!({
        "id": format!("{author}:{sent_at}"), "conversationId": chat, "authorId": author,
        "sentAt": sent_at, "receivedAt": sent_at, "body": "", "ranges": [], "attachments": [],
        "reactions": [], "status": "read", "kind": "normal",
    });
    for (key, value) in fields.as_object().expect("an object") {
        base[key] = value.clone();
    }
    serde_json::from_value(base).expect("a message")
}

pub fn text(chat: &str, author: &str, sent_at: i64, body: &str) -> Message {
    msg(chat, author, sent_at, json!({ "body": body }))
}

pub fn id(author: &str, sent_at: i64) -> MessageId {
    MessageId::new(&author.into(), sent_at)
}

pub fn add(history: &mut History, messages: Vec<Message>) -> Vec<Message> {
    history
        .upsert_many(messages, Batch::Newer, merge_duplicate)
        .expect("stored")
        .messages
}

pub fn put(history: &mut History, message: Message) -> Message {
    history
        .upsert(message, merge_duplicate)
        .expect("stored")
        .message
}

pub fn all(history: &mut History, in_chat: &str) -> Vec<Message> {
    history
        .page(&chat(in_chat), From::Oldest, 100_000)
        .expect("page")
}

pub fn bodies(messages: &[Message]) -> Vec<&str> {
    messages.iter().map(|m| m.body.as_str()).collect()
}

pub fn sent(messages: &[Message]) -> Vec<i64> {
    messages.iter().map(|m| m.sent_at).collect()
}

pub fn entry(nonce: &str, in_chat: &str, created_at: i64) -> OutboxEntry {
    OutboxEntry {
        nonce: nonce.to_owned(),
        chat: chat(in_chat),
        created_at,
        payload: format!("send {nonce}").into_bytes(),
    }
}

/// A history in a directory of its own, which can be closed, reopened and damaged.
pub struct OnDisk {
    pub dir: tempfile::TempDir,
    pub key: [u8; 32],
}

impl OnDisk {
    pub fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("a temp dir"),
            key: *Key32::random().as_bytes(),
        }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.path().join("history.db")
    }

    pub fn open(&self) -> History {
        let key = Key32::from_slice(&self.key).expect("32 bytes");
        History::open(self.path(), &key).expect("opens")
    }

    /// The file as someone without the key sees it.
    pub fn raw(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.path()).expect("sqlite")
    }

    pub fn exec(&self, sql: &str) -> usize {
        self.raw().execute(sql, []).expect("sql")
    }

    pub fn rows(&self, table: &str) -> i64 {
        self.raw()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .expect("count")
    }
}
