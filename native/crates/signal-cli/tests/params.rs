//! Requests become the parameters the TypeScript sends.

#![allow(clippy::unwrap_used, reason = "a helper of a test fails on the spot")]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::{object, replay, str_of};
use serde_json::{Value, json};
use snowdrop_core::backend::{
    AvatarChange, FailureReason, GroupChange, Media, MessageRef, NewGroup, OutgoingPoll,
    PollVoteInput, ProfileUpdate, ReceiptOutcome, SyncOutcome,
};
use snowdrop_core::error::{Error, Outcome};
use snowdrop_domain::conversation::{GroupLinkMode, GroupPermission};
use snowdrop_domain::message::{BodyRange, Quote};
use snowdrop_domain::{ContactId, ConversationId};
use snowdrop_signal_cli::errors::{RpcError, kind_name};
use snowdrop_signal_cli::identity::SelfIdentity;
use snowdrop_signal_cli::params::{self, CustomEmoji, MessageInput, PreviewParam};
use snowdrop_signal_cli::{media, wire};

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn ids(value: &Value) -> Vec<ContactId> {
    serde_json::from_value(value.clone()).unwrap_or_default()
}

fn picture(content_type: &str, base64: &str) -> Media {
    Media {
        content_type: content_type.to_owned(),
        bytes: Arc::from(media::decode_base64(base64).unwrap()),
    }
}

/// The TypeScript takes a group photo as a data URI.
fn photo(value: &Value) -> Option<Media> {
    let (content_type, base64) = value.as_str()?[5..].split_once(";base64,").unwrap();
    Some(picture(content_type, base64))
}

fn permission(value: &Value) -> Option<GroupPermission> {
    serde_json::from_value(value.clone()).ok()
}

fn reason(reason: FailureReason) -> &'static str {
    match reason {
        FailureReason::Unregistered => "unregistered",
        FailureReason::UntrustedIdentity => "untrusted-identity",
        FailureReason::RateLimited => "rate-limited",
        FailureReason::Network => "network",
        FailureReason::Unknown => "unknown",
    }
}

fn failures(list: &[snowdrop_core::backend::RecipientFailure]) -> Value {
    list.iter()
        .map(|f| json!({ "recipientId": f.recipient, "reason": reason(f.reason) }))
        .collect()
}

#[allow(clippy::too_many_lines, reason = "one arm per call")]
fn call(name: &str, args: &Value) -> Result<Value, Error> {
    let none = |id: &str| Some(id.to_owned());
    Ok(match name {
        "target" => {
            let addresses: BTreeMap<String, Option<String>> =
                serde_json::from_value(args["addresses"].clone()).unwrap();
            let me = SelfIdentity::new("f0000000-0000-4000-8000-000000000000", ["+15550000000"]);
            let address = |id: &str| addresses.get(id).map_or_else(|| none(id), Clone::clone);
            let chat: ConversationId = serde_json::from_value(args["id"].clone()).unwrap();
            json!(params::target_params(&chat, &me, &address)?)
        }
        "dataUri" => json!(params::to_data_uri(
            str_of(args, "type"),
            str_of(args, "name"),
            str_of(args, "base64"),
        )?),
        "profile" => {
            let avatar = match args.get("avatar") {
                None => AvatarChange::Keep,
                Some(Value::Null) => AvatarChange::Remove,
                Some(a) => {
                    AvatarChange::Set(picture(str_of(a, "contentType"), str_of(a, "base64")))
                }
            };
            json!(params::profile_params(&ProfileUpdate {
                given_name: str_of(args, "givenName").to_owned(),
                family_name: str_of(args, "familyName").to_owned(),
                about: str_of(args, "about").to_owned(),
                about_emoji: str_of(args, "aboutEmoji").to_owned(),
                avatar,
            })?)
        }
        "groupChange" => {
            let c = &args["change"];
            let rules = &c["permissions"];
            json!(params::group_change_params(
                str_of(args, "groupId"),
                &GroupChange {
                    title: text(&c["title"]),
                    description: text(&c["description"]),
                    avatar: photo(&c["avatar"]),
                    add_members: ids(&c["addMemberIds"]),
                    remove_members: ids(&c["removeMemberIds"]),
                    add_admins: ids(&c["addAdminIds"]),
                    remove_admins: ids(&c["removeAdminIds"]),
                    link: serde_json::from_value::<GroupLinkMode>(c["link"].clone()).ok(),
                    reset_link: c["resetLink"].as_bool().unwrap_or(false),
                    who_adds_members: permission(&rules["addMember"]),
                    who_edits_details: permission(&rules["editDetails"]),
                    who_sends: permission(&rules["sendMessages"]),
                }
            )?)
        }
        "newGroup" => json!(params::new_group_params(&NewGroup {
            title: str_of(args, "title").to_owned(),
            members: ids(&args["memberIds"]),
            avatar: photo(&args["avatar"]),
        })?),
        "message" => {
            let ranges: Vec<BodyRange> = serde_json::from_value(args["ranges"].clone()).unwrap();
            let quote: Option<Quote> = serde_json::from_value(args["quote"].clone()).unwrap();
            let attachments: Vec<String> =
                serde_json::from_value(args["attachments"].clone()).unwrap_or_default();
            let emoji: Vec<CustomEmoji> = args["customEmoji"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|e| CustomEmoji {
                    name: str_of(e, "name").to_owned(),
                    attachment: str_of(e, "dataUrl").to_owned(),
                })
                .collect();
            let preview = args.get("preview").map(|p| PreviewParam {
                url: str_of(p, "url").to_owned(),
                title: str_of(p, "title").to_owned(),
                description: text(&p["description"]),
                image: text(&p["image"]),
            });
            json!(params::message_params(&MessageInput {
                body: str_of(args, "body"),
                ranges: &ranges,
                quote: quote.as_ref(),
                attachments: &attachments,
                voice_note: args["voiceNote"].as_bool().unwrap_or(false),
                edit_timestamp: args["editTimestamp"].as_i64(),
                custom_emoji: &emoji,
                preview: preview.as_ref(),
                sticker: args["sticker"].as_str(),
            }))
        }
        "pollCreate" => json!(params::poll_create_params(&OutgoingPoll {
            question: str_of(args, "question").to_owned(),
            options: serde_json::from_value(args["options"].clone()).unwrap(),
            allow_multiple: args["allowMultiple"].as_bool().unwrap(),
        })?),
        "pollVote" => json!(params::poll_vote_params(&PollVoteInput {
            chat: ConversationId::default(),
            poll: MessageRef {
                author: ContactId::from(str_of(args, "pollAuthorId")),
                sent_at: args["pollSentAt"].as_i64().unwrap(),
            },
            options: serde_json::from_value(args["optionIndexes"].clone()).unwrap(),
            // One past what the type holds is as refused as the largest it does.
            vote_count: u32::try_from(args["voteCount"].as_u64().unwrap()).unwrap_or(u32::MAX),
        })?),
        "sticker" => json!(params::sticker_param(
            str_of(args, "packId"),
            u32::try_from(args["stickerId"].as_u64().unwrap()).unwrap(),
        )?),
        "quoteAttachments" => {
            let files: Vec<_> = serde_json::from_value(args["attachments"].clone()).unwrap();
            json!(params::quote_attachment_params(&files))
        }
        "pinDuration" => json!(params::pin_duration(
            args["seconds"].as_u64().map(|s| u32::try_from(s).unwrap())
        )),
        "readReplies" => {
            let summary = params::summarise_read_replies(args["replies"].as_array().unwrap());
            let receipt = match &summary.receipt {
                ReceiptOutcome::NoneSent => "none",
                ReceiptOutcome::Success => "success",
                ReceiptOutcome::Failed(why) => why,
            };
            let sync = match &summary.sync {
                SyncOutcome::NoneSent => "none",
                SyncOutcome::Unreported => "unreported",
                SyncOutcome::Success => "success",
                SyncOutcome::Failed(why) => why,
            };
            json!({ "receipt": receipt, "sync": sync })
        }
        "recipientFailures" => wire::send_result(&args["result"]).map_or(Value::Null, |reply| {
            failures(&params::recipient_failures(&reply))
        }),
        "sendError" => {
            let error = RpcError::from_reply(-1, "Failed to send", Some(args["data"].clone()));
            let error = params::enrich_send_error(error);
            let outcome = match error.error.outcome {
                Outcome::NotSent => "not-sent",
                Outcome::MaybeSent => "maybe-sent",
                Outcome::Unknown => "unknown",
            };
            json!({
                "kind": kind_name(error.error.kind),
                "failures": failures(&error.failures),
                "retryAfter": error.retry_after_secs,
                "outcome": outcome,
            })
        }
        other => panic!("no such call: {other}"),
    })
}

#[test]
fn params_of_every_call() {
    replay("params", |input| {
        let name = str_of(input, "call");
        match call(name, &input["args"]) {
            Ok(ok) => object([("ok", Some(ok))]),
            // The TypeScript throws a plain error here; only that it refuses is the same.
            Err(_) if name == "sticker" => {
                json!({ "error": "other", "message": "Invalid sticker" })
            }
            Err(e) => json!({ "error": kind_name(e.kind), "message": e.detail }),
        }
    });
}
