//! Every recorded envelope gives the events the TypeScript gave.

#![allow(clippy::unwrap_used, reason = "a helper of a test fails on the spot")]

mod common;

use std::collections::BTreeMap;

use common::{object, replay};
use serde_json::{Value, json};
use snowdrop_core::backend::{Event, MessageRef, PhoneAnswer, ReceiptKind};
use snowdrop_signal_cli::identity::SelfIdentity;
use snowdrop_signal_cli::normalise::{AdapterEvent, Context, normalise_receive};

const SELF: &str = "f0000000-0000-4000-8000-000000000000";
const SELF_NUMBER: &str = "+15550000000";

fn target(reference: &MessageRef) -> [(&'static str, Value); 2] {
    [
        ("authorId", json!(reference.author)),
        ("sentAt", json!(reference.sent_at)),
    ]
}

fn reference(value: &MessageRef) -> Value {
    Value::Object(
        target(value)
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
    )
}

fn answer(answer: PhoneAnswer) -> &'static str {
    match answer {
        PhoneAnswer::Accept => "accept",
        PhoneAnswer::UnblockAndAccept => "unblockAndAccept",
        PhoneAnswer::Delete => "delete",
        PhoneAnswer::Block => "block",
        PhoneAnswer::BlockAndDelete => "blockAndDelete",
        PhoneAnswer::Spam => "spam",
        PhoneAnswer::BlockAndSpam => "blockAndSpam",
    }
}

fn payload(kind: &str, payload: &Value) -> Value {
    json!({ "kind": kind, "payload": payload })
}

/// The event as the TypeScript shapes it.
fn shaped(event: &AdapterEvent) -> Value {
    match event {
        AdapterEvent::Event(event) => domain(event),
        AdapterEvent::ExpirationChanged { chat, seconds } => {
            json!({ "kind": "expirationChanged", "conversationId": chat, "seconds": seconds })
        }
        AdapterEvent::GroupChanged {
            group_id,
            chat,
            actor,
            sent_at,
        } => json!({
            "kind": "groupChanged", "groupId": group_id, "conversationId": chat,
            "actorId": actor, "sentAt": sent_at,
        }),
        AdapterEvent::ContactsChanged => json!({ "kind": "contactsChanged" }),
        AdapterEvent::DirectoryHint { sync_type } => object([
            ("kind", Some(json!("directoryHint"))),
            ("syncType", sync_type.as_ref().map(|t| json!(t))),
        ]),
    }
}

#[allow(clippy::too_many_lines, reason = "one arm per event")]
fn domain(event: &Event) -> Value {
    match event {
        Event::Message { message, server_at } => object([
            ("kind", Some(json!("message"))),
            ("payload", Some(json!(message))),
            ("serverAt", server_at.map(|at| json!(at))),
        ]),
        Event::Edited(edit) => payload(
            "messageEdited",
            &object([
                ("conversationId", Some(json!(edit.chat))),
                ("authorId", Some(json!(edit.target.author))),
                ("targetSentAt", Some(json!(edit.target.sent_at))),
                ("body", Some(json!(edit.body))),
                ("ranges", Some(json!(edit.ranges))),
                ("editedAt", Some(json!(edit.edited_at))),
                ("serverAt", edit.server_at.map(|at| json!(at))),
                (
                    "previews",
                    (!edit.previews.is_empty()).then(|| json!(edit.previews)),
                ),
            ]),
        ),
        Event::Deleted {
            chat,
            target,
            by_admin,
        } => payload(
            "messageDeleted",
            &object([
                ("conversationId", Some(json!(chat))),
                ("authorId", Some(json!(target.author))),
                ("targetSentAt", Some(json!(target.sent_at))),
                ("deletedBy", by_admin.as_ref().map(|by| json!(by))),
            ]),
        ),
        Event::Pinned {
            chat,
            target,
            pinned,
            by,
            at,
        } => payload(
            "messagePinned",
            &json!({
                "conversationId": chat, "targetAuthorId": target.author,
                "targetSentAt": target.sent_at, "pinned": pinned, "by": by, "at": at,
            }),
        ),
        Event::Reaction {
            chat,
            target,
            reaction,
            remove,
            server_at,
        } => payload(
            "reaction",
            &object([
                ("conversationId", Some(json!(chat))),
                ("targetAuthorId", Some(json!(target.author))),
                ("targetSentAt", Some(json!(target.sent_at))),
                ("reaction", Some(json!(reaction))),
                ("remove", Some(json!(remove))),
                ("serverAt", server_at.map(|at| json!(at))),
            ]),
        ),
        Event::PollVote {
            chat,
            target,
            vote,
            server_at,
        } => payload(
            "pollVote",
            &object([
                ("conversationId", Some(json!(chat))),
                ("targetAuthorId", Some(json!(target.author))),
                ("targetSentAt", Some(json!(target.sent_at))),
                ("voterId", Some(json!(vote.voter_id))),
                ("optionIndexes", Some(json!(vote.option_indexes))),
                ("voteCount", Some(json!(vote.vote_count))),
                ("at", Some(json!(vote.at))),
                ("serverAt", server_at.map(|at| json!(at))),
            ]),
        ),
        Event::PollEnded {
            chat,
            target,
            at,
            server_at,
        } => payload(
            "pollTerminate",
            &object([
                ("conversationId", Some(json!(chat))),
                ("authorId", Some(json!(target.author))),
                ("targetSentAt", Some(json!(target.sent_at))),
                ("at", Some(json!(at))),
                ("serverAt", server_at.map(|at| json!(at))),
            ]),
        ),
        Event::Receipt {
            from,
            sent_ats,
            kind,
        } => {
            let kind = match kind {
                ReceiptKind::Delivered => "delivered",
                ReceiptKind::Read => "read",
                ReceiptKind::Viewed => "viewed",
            };
            payload(
                "receipt",
                &json!({ "authorId": from, "sentAts": sent_ats, "type": kind }),
            )
        }
        Event::Typing { chat, who, typing } => payload(
            "typing",
            &json!({ "conversationId": chat, "authorId": who, "typing": typing }),
        ),
        Event::ReadElsewhere { messages, at } => payload(
            "readSync",
            &object([
                ("readAt", at.map(|at| json!(at))),
                (
                    "messages",
                    Some(messages.iter().map(reference).collect::<Value>()),
                ),
            ]),
        ),
        Event::RequestAnswered {
            chat,
            also_known_as,
            answer: given,
            at,
        } => payload(
            "messageRequestResponse",
            &object([
                ("conversationId", Some(json!(chat))),
                ("alsoKnownAs", also_known_as.as_ref().map(|id| json!(id))),
                ("answer", Some(json!(answer(*given)))),
                ("at", Some(json!(at))),
            ]),
        ),
        Event::IdentityMarked {
            contact,
            verified,
            at,
        } => payload(
            "identityVerified",
            &json!({ "contactId": contact, "verified": verified, "at": at }),
        ),
        Event::DeletedForMe(deleted) => {
            let messages: Value = deleted
                .messages
                .iter()
                .map(|(chat, m)| {
                    let mut value = reference(m);
                    value["conversationId"] = json!(chat);
                    value
                })
                .collect();
            let chats: Value = deleted
                .chats
                .iter()
                .map(|c| {
                    json!({
                        "conversationId": c.chat,
                        "mostRecent": c.newest.iter().map(reference).collect::<Value>(),
                        "mostRecentNonExpiring":
                            c.newest_lasting.iter().map(reference).collect::<Value>(),
                        "isFullDelete": c.whole,
                    })
                })
                .collect();
            let files: Vec<Value> = deleted
                .attachments
                .iter()
                .map(|a| {
                    object([
                        ("conversationId", Some(json!(a.chat))),
                        ("authorId", Some(json!(a.message.author))),
                        ("sentAt", Some(json!(a.message.sent_at))),
                        ("clientUuid", a.client_uuid.as_ref().map(|v| json!(v))),
                        ("digest", a.digest.as_ref().map(|v| json!(v))),
                        ("plaintextHash", a.plaintext_hash.as_ref().map(|v| json!(v))),
                    ])
                })
                .collect();
            payload(
                "deleteForMe",
                &object([
                    ("messages", Some(messages)),
                    ("conversations", Some(chats)),
                    ("attachments", (!files.is_empty()).then(|| json!(files))),
                    ("serverAt", deleted.server_at.map(|at| json!(at))),
                ]),
            )
        }
        other => panic!("an event no envelope makes: {other:?}"),
    }
}

fn map(value: &Value) -> BTreeMap<String, String> {
    serde_json::from_value(value.clone()).unwrap()
}

fn events(input: &Value) -> Value {
    let identity = SelfIdentity::new(SELF, [SELF_NUMBER]);
    let peers = map(&input["peers"]);
    let names = map(&input["names"]);
    let resolve = |id: &str| peers.get(id).cloned().unwrap_or_else(|| id.to_owned());
    let name_of = |id: &str| names.get(id).cloned();
    let context = Context {
        identity: &identity,
        resolve_peer: &resolve,
        name_of: &name_of,
        now: input["now"].as_i64().unwrap(),
        skipped: &|_| {},
    };
    normalise_receive(&input["payload"], &context)
        .iter()
        .map(shaped)
        .collect()
}

#[test]
fn envelopes() {
    replay("envelopes", events);
}
