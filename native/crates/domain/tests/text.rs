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

/// Eight times the text may take about eight times as long. If each place were searched from again,
/// it would be 64 times. Against a limit in seconds it would be the machine that is tested.
#[test]
fn a_hostile_text_takes_no_longer_than_its_length() {
    const SHORT: usize = 4 * 1024;
    const TIMES: usize = 8;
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
        // The fastest of a few: whatever else the machine does only makes it slower.
        let takes = |length: usize| {
            let text = unit.repeat(length / unit.len());
            let times = (0..3).map(|_| {
                let started = Instant::now();
                links::find(&text);
                started.elapsed()
            });
            times.min().unwrap()
        };
        let (short, long) = (takes(SHORT), takes(SHORT * TIMES));
        assert!(long < short * 24, "{unit}: {short:?}, then {long:?}");
    }
}

#[test]
fn sizes_are_written_the_same() {
    replay("format_bytes", |bytes: &u64| format_bytes(*bytes));
}
