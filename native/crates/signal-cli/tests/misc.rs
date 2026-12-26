//! The smaller parts: versions, pictures, errors, peers, identity, the event stream.

#![allow(clippy::unwrap_used, reason = "a helper of a test fails on the spot")]

mod common;

use common::{replay, str_of};
use serde_json::{Value, json};
use snowdrop_core::backend::Feature;
use snowdrop_core::error::{Error, Outcome};
use snowdrop_domain::{ContactId, ConversationId};
use snowdrop_signal_cli::capabilities::{features_for_version, supports_history_sticker_pack};
use snowdrop_signal_cli::errors::{self, Circumstances, kind_for_rpc_code, kind_name};
use snowdrop_signal_cli::group_changes::GroupChangeTracker;
use snowdrop_signal_cli::identity::SelfIdentity;
use snowdrop_signal_cli::peers::DirectPeers;
use snowdrop_signal_cli::sse::{SseItem, SseParser};
use snowdrop_signal_cli::{history, media, wire};

fn feature(name: &str) -> Feature {
    match name {
        "customEmojiDelivery" => Feature::CustomEmojiDelivery,
        "attachmentBackfill" => Feature::AttachmentBackfill,
        "stickerPackInstall" => Feature::StickerPackInstall,
        "phonePrivacy" => Feature::PhonePrivacy,
        "readSync" => Feature::ReadSync,
        "catchingUpSignal" => Feature::CatchingUpSignal,
        "orderedCatchingUp" => Feature::OrderedCatchingUp,
        "deleteSync" => Feature::DeleteSync,
        "attachmentDelete" => Feature::AttachmentDelete,
        "largeRequests" => Feature::LargeRequests,
        other => panic!("no such feature: {other}"),
    }
}

const FEATURES: [&str; 10] = [
    "customEmojiDelivery",
    "attachmentBackfill",
    "stickerPackInstall",
    "phonePrivacy",
    "readSync",
    "catchingUpSignal",
    "orderedCatchingUp",
    "deleteSync",
    "attachmentDelete",
    "largeRequests",
];

fn peers(input: &Value) -> Value {
    let mut stored = input["stored"].as_str().map(str::to_owned);
    let mut store = DirectPeers::load(stored.as_deref());
    let answers: Vec<Value> = input["peers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|op| {
            let a = op[1].as_str();
            let id = a.unwrap_or_default();
            let answer = match op[0].as_str().unwrap() {
                "pair" => {
                    store.learn_pair(a, op[2].as_str());
                    Value::Null
                }
                "touch" => json!(store.touch(id, op[2].as_i64().unwrap())),
                "resolve" => json!(store.resolve(id)),
                "address" => json!(store.address_for(id)),
                "has" => json!(store.has(id)),
                _ => {
                    store = DirectPeers::load(stored.as_deref());
                    Value::Null
                }
            };
            if let Some(changed) = store.take_unsaved() {
                stored = Some(changed);
            }
            answer
        })
        .collect();
    let entries: Vec<Value> = store.entries().map(|(id, at)| json!([id, at])).collect();
    let saved = stored.map(|s| serde_json::from_str::<Value>(&s).unwrap_or(Value::String(s)));
    json!({ "answers": answers, "entries": entries, "saved": saved })
}

fn sse(input: &Value) -> Value {
    let mut parser = SseParser::new(str_of(input, "lastId"));
    let out: Vec<Value> = input["chunks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|chunk| parser.feed(chunk.as_str().unwrap().as_bytes()))
        .map(|item| match item {
            SseItem::Event(e) => json!({
                "event": { "type": e.kind, "data": e.data, "lastEventId": e.last_event_id }
            }),
            SseItem::Retry(ms) => json!({ "retry": ms }),
            SseItem::Comment(text) => json!({ "comment": text }),
        })
        .collect();
    json!({ "out": out, "lastId": parser.last_event_id() })
}

fn archive(value: Option<&Value>) -> Value {
    let failed = || json!({ "error": true });
    json!({
        "decimal": history::decimal(value).map_or_else(|_| failed(), |v| json!(v)),
        "sentTime": history::sent_time(value).map_or_else(|_| failed(), |v| json!(v)),
        "uint32": history::uint32(value, None),
        "uint32Or0": history::uint32(value, Some(0)),
        "hex": history::hex_bytes(value),
        "uuid": history::backup_uuid(value),
    })
}

#[allow(clippy::too_many_lines, reason = "one arm per part")]
fn answer(input: &Value) -> Value {
    if let Some(version) = input.get("version") {
        let found = features_for_version(version.as_str());
        let names: Vec<&str> = FEATURES
            .into_iter()
            .filter(|name| found.has(feature(name)))
            .collect();
        return json!({
            "features": names,
            "historyStickerPack": supports_history_sticker_pack(version.as_str()),
        });
    }
    if let Some(bytes) = input["bytes"].as_str() {
        let decoded = media::decode_base64(bytes);
        return json!({
            "avatar": media::sniff_avatar_type(bytes),
            "decoded": decoded.as_ref().map_or_else(|| json!({ "error": true }), |d| json!(d)),
            "sticker": decoded.as_deref().map(media::sniff_sticker_media_type),
            "safe": media::safe_media_type(str_of(input, "type")),
            "edge": media::thumbnail_edge(input["ratio"].as_f64().unwrap()),
            "concurrency": media::AVATAR_CONCURRENCY,
        });
    }
    if let Some(code) = input["code"].as_i64() {
        return json!(kind_name(kind_for_rpc_code(code, str_of(input, "message"))));
    }
    if let Some(kind) = input["kind"].as_str() {
        let kind = serde_json::from_value(json!(kind)).unwrap();
        let outcome = |name: &str| match name {
            "not-sent" => Outcome::NotSent,
            "maybe-sent" => Outcome::MaybeSent,
            _ => Outcome::Unknown,
        };
        let e: Error = errors::signal_error(
            kind,
            "m",
            Circumstances {
                status: input["status"].as_u64().map(|s| u16::try_from(s).unwrap()),
                request_sent: input["requestSent"].as_bool().unwrap(),
                outcome: input["outcome"].as_str().map(outcome),
            },
        );
        let outcome = match e.outcome {
            Outcome::NotSent => "not-sent",
            Outcome::MaybeSent => "maybe-sent",
            Outcome::Unknown => "unknown",
        };
        return json!({ "transient": e.transient, "outcome": outcome });
    }
    if input.get("peers").is_some() {
        return peers(input);
    }
    if let Some(identity) = input["identity"].as_array() {
        let mut ids = identity.iter().map(|v| v.as_str().unwrap());
        let mut who = SelfIdentity::new(ids.next().unwrap(), ids);
        for pair in input["pairs"].as_array().unwrap() {
            who.learn_pair(pair[0].as_str(), pair[1].as_str());
        }
        let aliases: Vec<&str> = who.aliases().collect();
        return json!({ "aliases": aliases, "number": who.number() });
    }
    if let Some(turns) = input["turns"].as_array() {
        let mut tracker = GroupChangeTracker::default();
        return turns
            .iter()
            .map(|turn| {
                let id = ConversationId::parse(turn[1].as_str().unwrap()).unwrap();
                if turn[0] == "arrived" {
                    tracker.arrived(&id, None, &ContactId::from(turn[2].as_str().unwrap()));
                    return Value::Null;
                }
                let taken = tracker.take(&id);
                json!({ "last": taken.last, "actor": taken.actor })
            })
            .collect();
    }
    if input.get("chunks").is_some() {
        return sse(input);
    }
    if let Some(packs) = input.get("packs") {
        return json!(wire::sticker_packs(packs));
    }
    if let Some(identities) = input.get("identities") {
        return json!(wire::identities(identities));
    }
    archive(input.get("archive"))
}

#[test]
fn smaller_parts() {
    replay("misc", answer);
}
