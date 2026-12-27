//! Text and ids answer as the TypeScript does.

mod common;

use std::time::Instant;

use common::replay;
use serde::Deserialize;
use snowdrop_domain::attachments::format_bytes;
use snowdrop_domain::links::{self, Link};
use snowdrop_domain::segments::{Segment, Spoilers, plain_text, segments};
use snowdrop_domain::text::utf16_len;
use snowdrop_domain::{
    BodyRange, ConversationId, ConversationKind, MessageId, markdown, markdown_writer,
};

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
fn ranges_become_the_same_markdown() {
    replay("to_markdown", |it: &Ranged| {
        markdown_writer::write(&it.body, &it.ranges, &|id| format!("name of {id}"))
    });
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

/// `[start, end, text, href]`, in UTF-16 units.
type Found = (usize, usize, String, String);

#[derive(Debug, PartialEq, Deserialize)]
struct Links {
    all: Vec<Found>,
    explicit: Vec<Found>,
}

#[test]
fn the_same_parts_of_a_text_are_links() {
    replay("links", |text: &String| {
        let say = |links: Vec<Link>| {
            let links = links.into_iter().map(|link| {
                let start = utf16_len(&text[..link.at.start]);
                let typed = &text[link.at.clone()];
                let end = start + utf16_len(typed);
                (start, end, typed.to_owned(), link.href)
            });
            links.collect()
        };
        Links {
            all: say(links::find(text)),
            explicit: say(links::explicit(text)),
        }
    });
}

#[test]
fn a_hostile_text_is_searched_in_no_time() {
    /// As much text as a message can have.
    const LONGEST: usize = 64 * 1024;
    let units = [
        "x.co/(",
        "x.co/[",
        "x.co/(a[b{",
        "mailto:",
        "www.",
        "a.com ",
        "x.co/\"",
        "a.",
        "+a.",
        "a+",
        "//+a.",
        "$",
        "https://",
        "//",
    ];
    for unit in units {
        let text = unit.repeat(LONGEST / unit.len());
        let started = Instant::now();
        links::find(&text);
        assert!(started.elapsed().as_secs() < 2, "{unit}");
    }
}

#[test]
fn sizes_are_written_the_same() {
    replay("format_bytes", |bytes: &u64| format_bytes(*bytes));
}
