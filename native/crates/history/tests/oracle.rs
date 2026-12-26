//! Random runs of operations, against what the TypeScript in-memory repository answers
//! (native/oracle/history.golden.ts).
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use common::{chat, seq};
use serde::Deserialize;
use serde_json::{Value, json};
use snowdrop_domain::gallery::GalleryKind;
use snowdrop_domain::message::MessageStatus;
use snowdrop_domain::message_ops::{apply_delete, merge_duplicate, merge_outgoing_commit};
use snowdrop_domain::{ContactId, Message, MessageId};
use snowdrop_history::{Batch, From, History, OutboxEntry, Scan, Search, SentMedia};

/// What sealing adds to a stored original: a version, a nonce and a tag.
const SEALING: u64 = 1 + 24 + 16;

#[derive(Deserialize)]
struct Row {
    input: Run,
    output: Answers,
}

#[derive(Deserialize)]
struct Run {
    ops: Vec<Value>,
}

#[derive(Deserialize)]
struct Answers {
    pool: Vec<Message>,
    answers: Vec<Value>,
}

/// Puts the pooled messages back where the answers refer to them.
fn expand(value: &Value, pool: &[Message]) -> Value {
    match value {
        Value::Array(items) => items.iter().map(|v| expand(v, pool)).collect(),
        Value::Object(object) => {
            let at = object["$m"].as_u64().expect("a reference");
            json!(pool[usize::try_from(at).expect("small")])
        }
        other => other.clone(),
    }
}

fn text(op: &Value, key: &str) -> String {
    op[key].as_str().expect("a string").to_owned()
}

fn whole(op: &Value, key: &str) -> i64 {
    op[key].as_i64().expect("a whole number")
}

fn count(op: &Value) -> usize {
    usize::try_from(whole(op, "limit")).expect("a limit")
}

fn message(value: &Value) -> Message {
    serde_json::from_value(value.clone()).expect("a message")
}

/// A JSON number as JavaScript would print it, so that 2 and 2.0 are one.
fn number(value: f64) -> Value {
    json!(snowdrop_domain::Seq::new(value))
}

fn normalise(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(normalise).collect(),
        Value::Number(n) => number(n.as_f64().expect("finite")),
        other => other,
    }
}

struct Player {
    history: History,
    reserved: std::collections::HashMap<String, snowdrop_domain::Seq>,
}

impl Player {
    #[allow(clippy::too_many_lines, reason = "one arm per operation")]
    fn play(&mut self, op: &Value) -> Value {
        let h = &mut self.history;
        let in_chat = || chat(&text(op, "chat"));
        let id = || serde_json::from_value::<MessageId>(op["id"].clone()).expect("an id");
        let before = || op["before"].as_f64().map(seq);
        let older_than = || op["olderThan"].as_i64();
        let scan = &mut Scan::default();
        match text(op, "op").as_str() {
            "upsert" => {
                let r = h.upsert(message(&op["message"]), merge_duplicate).unwrap();
                json!([r.message, r.created])
            }
            "many" => {
                let batch = match text(op, "batch").as_str() {
                    "newer" => Batch::Newer,
                    "older" => Batch::Older,
                    _ => Batch::Placed,
                };
                let messages = op["messages"].as_array().unwrap().iter().map(message);
                let r = h
                    .upsert_many(messages.collect(), batch, merge_duplicate)
                    .unwrap();
                json!([r.messages, r.placed])
            }
            "update" => {
                let edit = &op["edit"];
                json!(
                    h.update(&id(), |mut m| {
                        match text(edit, "kind").as_str() {
                            "body" => m.body = text(edit, "body"),
                            "delete" => apply_delete(&mut m, None),
                            "strip" => m.attachments.clear(),
                            "pin" => m.pinned = edit["pinned"].as_bool(),
                            "expire" => m.expires_at = edit["at"].as_i64(),
                            _ => m.conversation_id = chat(&text(edit, "chat")),
                        }
                        m
                    })
                    .unwrap()
                )
            }
            "delete" => json!(h.delete(&id()).unwrap()),
            "get" => json!(h.get(&id()).unwrap()),
            "allocate" => json!(h.allocate_seq().unwrap()),
            "timers" => json!(h.pending_history_timers().unwrap()),
            "nextExpiry" => json!(h.next_expiry().unwrap()),
            "page" => {
                let at = || seq(op["seq"].as_f64().unwrap());
                let from = match text(op, "from").as_str() {
                    "newest" => From::Newest,
                    "oldest" => From::Oldest,
                    "before" => From::Before(at()),
                    _ => From::After(at()),
                };
                json!(h.page(&in_chat(), from, count(op)).unwrap())
            }
            "listAfter" => {
                let after = seq(op["seq"].as_f64().unwrap());
                json!(h.list_after(&in_chat(), after).unwrap())
            }
            "latest" => json!(h.latest(&in_chat()).unwrap()),
            "latestReal" => json!(h.latest_real(&in_chat()).unwrap()),
            "latestPreview" => json!(h.latest_preview(&in_chat()).unwrap()),
            "count" => json!(h.count(&in_chat()).unwrap()),
            "deleteChat" => json!(h.delete_conversation(&in_chat()).unwrap()),
            "mentions" => {
                let contact = ContactId::from(text(op, "contact"));
                json!(h.mentions(&contact, before(), count(op)).unwrap())
            }
            "pinned" => json!(h.pinned(&in_chat(), count(op)).unwrap()),
            "expired" => json!(h.expired(whole(op, "now"), count(op)).unwrap()),
            "search" => {
                let conversation = op["chat"].as_str().map(chat);
                let name = |id: &ContactId| format!("N {id}");
                let named = op["named"].as_bool().unwrap();
                let search = Search {
                    conversation: conversation.as_ref(),
                    limit: count(op),
                    name_for: named.then_some(&name),
                };
                json!(h.search(&text(op, "text"), search, scan).unwrap())
            }
            "media" => {
                let kind: GalleryKind = serde_json::from_value(op["kind"].clone()).unwrap();
                let found = h.media(&in_chat(), kind, before(), count(op), scan);
                json!(found.unwrap())
            }
            "inUse" => {
                let ids = serde_json::from_value(op["ids"].clone()).unwrap();
                json!(h.attachments_in_use(&ids, scan).unwrap())
            }
            "stage" => {
                let nonce = text(op, "nonce");
                let at = h.allocate_seq().unwrap();
                self.reserved.insert(nonce.clone(), at);
                let mut pending = message(&op["message"]);
                pending.id = MessageId::pending(&nonce);
                pending.nonce = Some(nonce.clone());
                pending.seq = Some(at);
                pending.status = MessageStatus::Pending;
                let entry = OutboxEntry {
                    nonce,
                    chat: pending.conversation_id.clone(),
                    created_at: whole(op, "createdAt"),
                    payload: Vec::new(),
                };
                h.stage_outgoing(&pending, &entry).unwrap();
                json!(at)
            }
            "commit" => {
                let nonce = text(op, "nonce");
                let mut sent = message(&op["message"]);
                sent.nonce = Some(nonce.clone());
                sent.seq = self.reserved.remove(&nonce).or(sent.seq);
                let media: Vec<SentMedia> = op["media"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|m| SentMedia {
                        id: text(m, "id"),
                        data: vec![0; usize::try_from(whole(m, "size")).unwrap()],
                    })
                    .collect();
                let r = h
                    .commit_outgoing(&nonce, &sent, merge_outgoing_commit, &media)
                    .unwrap();
                json!([r.message, r.created])
            }
            "discard" => json!(h.discard_outgoing(&text(op, "nonce")).unwrap()),
            "putOutbox" => {
                let entry = OutboxEntry {
                    nonce: text(op, "nonce"),
                    chat: in_chat(),
                    created_at: whole(op, "createdAt"),
                    payload: Vec::new(),
                };
                json!(h.put_outbox(&entry).unwrap())
            }
            "deleteOutbox" => json!(h.delete_outbox(&text(op, "nonce")).unwrap()),
            "listOutbox" => h
                .list_outbox()
                .unwrap()
                .iter()
                .map(|e| json!([e.nonce, e.chat, e.created_at]))
                .collect(),
            "cursor" => {
                let at = seq(op["seq"].as_f64().unwrap());
                json!(h.set_read_cursor(&in_chat(), at).unwrap())
            }
            "cursors" => {
                let cursors: Vec<_> = h.read_cursors().unwrap().into_iter().collect();
                json!(cursors)
            }
            "readMedia" => {
                json!(h.read_sent_media(&text(op, "id")).unwrap().map(|d| d.len()))
            }
            "usage" => {
                let u = h.sent_originals_usage(older_than(), scan).unwrap();
                json!([u.photos, u.bytes - u.photos * SEALING])
            }
            "drop" => {
                let mut d = h.drop_sent_originals(older_than().unwrap(), scan).unwrap();
                d.attachment_ids.sort();
                let plain = d.usage.bytes - d.usage.photos * SEALING;
                json!([d.usage.photos, plain, d.attachment_ids])
            }
            "clear" => {
                self.reserved.clear();
                json!(h.clear_messages().unwrap())
            }
            other => panic!("unknown operation {other}"),
        }
    }
}

#[test]
fn answers_every_operation_as_the_typescript_repository_does() {
    let rows: Vec<Row> =
        serde_json::from_str(include_str!("golden/history.json")).expect("the golden file");
    let mut checked = 0;
    for (run, row) in rows.iter().enumerate() {
        let mut player = Player {
            history: History::in_memory().unwrap(),
            reserved: std::collections::HashMap::new(),
        };
        assert_eq!(row.input.ops.len(), row.output.answers.len());
        for (step, (op, want)) in row.input.ops.iter().zip(&row.output.answers).enumerate() {
            let got = normalise(player.play(op));
            let want = normalise(expand(want, &row.output.pool));
            assert_eq!(got, want, "run {run}, step {step}: {op}");
            checked += 1;
        }
        assert_eq!(player.history.skipped(), 0);
    }
    assert!(checked > 4000, "only {checked} operations");
}
