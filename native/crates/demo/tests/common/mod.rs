//! The demo's world and events as the TypeScript writes them.
#![allow(dead_code, reason = "each test uses its part")]

use std::path::Path;

use serde_json::{Value, json};
use snowdrop_demo::{Chat, World};

mod plain;

#[allow(unused_imports, reason = "each test uses its part")]
pub use plain::{digest, plain};

/// 30 September 2026, 15:30 UTC.
pub const NOW: i64 = 1_790_782_200_000;

pub fn golden(name: &str) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.json"));
    let text = std::fs::read_to_string(path).expect("recorded");
    serde_json::from_str(&text).expect("a list")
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
