//! The phone's history, converted as the TypeScript converts it.

#![allow(clippy::unwrap_used, reason = "a helper of a test fails on the spot")]

mod common;

use std::collections::BTreeMap;

use common::replay;
use serde_json::{Value, json};
use snowdrop_domain::{ContactId, ConversationId};
use snowdrop_signal_cli::history::{BackupDirectory, BackupItem, backup_message};

const SELF: &str = "f0000000-0000-4000-8000-000000000000";
const ALICE: &str = "a1111111-1111-4111-8111-111111111111";
const BOB: &str = "b2222222-2222-4222-8222-222222222222";

fn or_error<T: serde::Serialize, E>(result: Result<T, E>) -> Value {
    result.map_or_else(|_| json!({ "error": true }), |v| json!(v))
}

fn answer(input: &Value) -> Value {
    let peers: BTreeMap<String, String> = serde_json::from_value(input["peers"].clone()).unwrap();
    let resolve = |id: &str| peers.get(id).cloned().unwrap_or_else(|| id.to_owned());
    let mut directory = BackupDirectory::new(ContactId::from(SELF));
    let added: Vec<Value> = input["frames"]
        .as_array()
        .unwrap()
        .iter()
        .map(|frame| or_error(directory.add(frame, &resolve)))
        .collect();
    let chat_ids: Result<Vec<Option<String>>, _> = [
        format!("dm:{ALICE}"),
        format!("dm:{BOB}"),
        format!("dm:{SELF}"),
        "group:Z3JvdXAtb25l".to_owned(),
        "dm:+15550001111".to_owned(),
    ]
    .iter()
    .map(|id| {
        let id = ConversationId::parse(id).unwrap();
        directory.chat_id(&id).map(|found| found.map(str::to_owned))
    })
    .collect();
    let now = input["now"].as_i64().unwrap();
    let messages: Vec<Value> = input["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            or_error(backup_message(&BackupItem {
                archive_id: "arc1",
                cursor: "7",
                item,
                directory: &directory,
                now,
            }))
        })
        .collect();
    json!({
        "added": added,
        "contacts": directory.contacts(),
        "conversations": or_error(directory.conversations()),
        "chatIds": or_error(chat_ids),
        "messages": messages,
    })
}

#[test]
fn history() {
    replay("history", answer);
}
