//! The demo's world and events as the TypeScript writes them.
#![allow(dead_code, reason = "each test uses its part")]

use std::fmt::Write as _;
use std::path::Path;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use snowdrop_demo::{Chat, World};

/// 30 September 2026, 15:30 UTC.
pub const NOW: i64 = 1_790_782_200_000;

pub fn golden(name: &str) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.json"));
    let text = std::fs::read_to_string(path).expect("recorded");
    serde_json::from_str(&text).expect("a list")
}

pub fn digest(text: &str) -> String {
    let mut out = String::new();
    for byte in &Sha256::digest(text)[..8] {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Sines differ in their last digits from one maths library to the next.
fn rounded(url: &str) -> String {
    let is_number = |c: char| c.is_ascii_digit() || c == '.';
    let mut out = String::with_capacity(url.len());
    let mut rest = url;
    while let Some(start) = rest.find(is_number) {
        let (before, from) = rest.split_at(start);
        let end = from.find(|c| !is_number(c)).unwrap_or(from.len());
        let (number, after) = from.split_at(end);
        out.push_str(before);
        match (number.split_once('.'), number.parse::<f64>()) {
            (Some((_, digits)), Ok(value)) if digits.len() > 6 => {
                let _ = write!(out, "{value:.6}");
            }
            _ => out.push_str(number),
        }
        rest = after;
    }
    out + rest
}

/// With `data:` addresses as their digests, as the recording has them.
pub fn plain(value: Value) -> Value {
    match value {
        Value::String(text) if text.starts_with("data:") => {
            Value::String(format!("sha:{}", digest(&rounded(&text))))
        }
        Value::Array(items) => items.into_iter().map(plain).collect(),
        Value::Object(fields) => {
            let fields = fields.into_iter().map(|(key, value)| (key, plain(value)));
            Value::Object(fields.collect::<Map<_, _>>())
        }
        other => other,
    }
}

pub fn chat_json(chat: &Chat) -> Value {
    json!({
        "conversation": chat.conversation,
        "history": chat.history,
        "lines": chat.lines.len(),
        "readUpTo": chat.read_up_to,
    })
}

pub fn world_json(world: &World) -> Value {
    let spaces = world.spaces.iter().map(|space| {
        let categories = space
            .categories
            .iter()
            .map(|(name, chats)| json!({ "name": name, "conversationIds": chats }));
        json!({
            "name": space.name,
            "emoji": space.emoji,
            "categories": categories.collect::<Vec<_>>(),
        })
    });
    json!({
        "me": world.me,
        "contacts": world.contacts.values().collect::<Vec<_>>(),
        "people": world.people,
        "keys": world.keys,
        "lively": world.lively,
        "spaces": spaces.collect::<Vec<_>>(),
        "pinned": world.pinned,
        "muted": world.muted,
        "changedKeys": world.changed_keys,
        "chats": world.chats.values().map(chat_json).collect::<Vec<_>>(),
    })
}
