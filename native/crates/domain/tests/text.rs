//! Text and ids answer as the TypeScript does.

mod common;

use common::replay;
use serde::Deserialize;
use snowdrop_domain::segments::{Segment, Spoilers, plain_text, segments};
use snowdrop_domain::{BodyRange, ConversationId, ConversationKind, MessageId, markdown};

#[derive(Debug, Deserialize)]
struct Ranged {
    body: String,
    ranges: Vec<BodyRange>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct PlainText {
    shown: String,
    masked: String,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MessageParts {
    author_id: String,
    sent_at: i64,
}

#[derive(Debug, PartialEq, Deserialize)]
struct ConversationParts {
    kind: ConversationKind,
    target: String,
}

#[test]
fn markdown_becomes_the_same_ranges() {
    replay("markdown", |text: &String| markdown::parse(text));
}

#[test]
fn escaping_is_the_same() {
    replay("escape_markdown", |text: &String| markdown::escape(text));
}

#[test]
fn ranges_become_the_same_segments() {
    replay("segments", |it: &Ranged| -> Vec<Segment> {
        segments(&it.body, &it.ranges)
    });
}

#[test]
fn plain_text_is_the_same() {
    replay("plain_text", |it: &Ranged| {
        let text = |spoilers| {
            plain_text(
                &it.body,
                &it.ranges,
                &|id| format!("name of {id}"),
                spoilers,
            )
        };
        PlainText {
            shown: text(Spoilers::Show),
            masked: text(Spoilers::Mask),
        }
    });
}

#[test]
fn message_ids_split_the_same() {
    replay("message_id", |id: &MessageId| {
        id.parts().map(|(author, sent_at)| MessageParts {
            author_id: author.to_string(),
            sent_at,
        })
    });
}

#[test]
fn conversation_ids_split_the_same() {
    replay("conversation_id", |id: &String| {
        ConversationId::parse(id).and_then(|id| {
            id.parts().map(|(kind, target)| ConversationParts {
                kind,
                target: target.to_owned(),
            })
        })
    });
}
