//! Text rules answer as the TypeScript does.

mod common;

use common::replay;
use serde::Deserialize;
use snowdrop_domain::body_limit::{cap_body, cap_message};
use snowdrop_domain::mentions::{attach_mentions, mentions_contact, mentions_of};
use snowdrop_domain::reaction_emoji::is_reaction_emoji;
use snowdrop_domain::search_text::{displayed_text, fold_text, fold_with_map, folded_terms};
use snowdrop_domain::summary::{PollIcon, message_summary};
use snowdrop_domain::text::{graphemes, strip_bidi_controls, strip_invisible, truncate_to_limits};
use snowdrop_domain::{BodyRange, ContactId, Message};

#[allow(clippy::struct_field_names, reason = "the names the golden file has")]
#[derive(Debug, PartialEq, Deserialize)]
struct Folded {
    folded: String,
    from: Vec<usize>,
    to: Vec<usize>,
}

/// The inclusive runs of code points for which `is` holds.
fn runs(is: impl Fn(char) -> bool) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for c in '\0'..=char::MAX {
        if !is(c) {
            continue;
        }
        let cp = u32::from(c);
        match out.last_mut() {
            Some(last) if last.1 + 1 == cp => last.1 = cp,
            _ => out.push((cp, cp)),
        }
    }
    out
}

#[test]
fn spoofing_characters_are_stripped() {
    replay("strip_bidi", |t: &String| {
        strip_bidi_controls(t).into_owned()
    });
    replay("strip_invisible", |t: &String| strip_invisible(t));
    replay("strip_invisible_joiners", |which: &String| {
        let joiner = if which == "zwj" {
            '\u{200d}'
        } else {
            '\u{200c}'
        };
        runs(|c| {
            let text: String = [c, joiner, c].into_iter().collect();
            strip_invisible(&text) == text
        })
    });
}

#[test]
fn characters_and_lengths_are_counted_the_same() {
    replay("graphemes", |t: &String| {
        graphemes(t).map(str::to_owned).collect::<Vec<_>>()
    });
    replay("utf8_length", |t: &String| t.len());
    replay("truncate", |(t, bytes, count): &(String, usize, usize)| {
        truncate_to_limits(t, *bytes, *count).to_owned()
    });
}

#[test]
fn one_emoji_is_a_reaction() {
    replay("reaction_emoji", |t: &String| is_reaction_emoji(t));
    replay("reaction_emoji_runs", |_: &String| {
        runs(|c| is_reaction_emoji(c.encode_utf8(&mut [0; 4])))
    });
}

#[test]
fn search_folds_the_same() {
    replay("fold", |t: &String| fold_text(t));
    replay("fold_with_map", |t: &String| {
        let out = fold_with_map(t);
        Folded {
            folded: out.folded,
            from: out.from,
            to: out.to,
        }
    });
    replay("folded_terms", |t: &String| folded_terms(t));
    replay("fold_table", |_: &String| {
        ('\0'..=char::MAX)
            .filter(|&c| !('\u{ac00}'..='\u{d7a3}').contains(&c) || u32::from(c) % 97 == 0)
            .filter_map(|c| {
                let text = c.to_string();
                let folded = fold_text(&text);
                (folded != text).then(|| (u32::from(c), folded))
            })
            .collect::<Vec<_>>()
    });
}

#[derive(Debug, Deserialize)]
struct Attach {
    body: String,
    ranges: Vec<BodyRange>,
    ids: Vec<ContactId>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Mentions {
    ids: Vec<ContactId>,
    ana: bool,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Displayed {
    plain: String,
    named: String,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Summaries {
    icon: String,
    bare: String,
}

#[test]
fn mentions_are_the_same() {
    replay("attach_mentions", |it: &Attach| {
        attach_mentions(&it.body, &it.ranges, &it.ids)
    });
    replay("mentions_of", |m: &Message| Mentions {
        ids: mentions_of(&m.ranges).cloned().collect(),
        ana: mentions_contact(&m.ranges, &ContactId::from("ana")),
    });
    replay("displayed_text", |m: &Message| Displayed {
        plain: displayed_text(m, None).into_owned(),
        named: displayed_text(m, Some(&|id| format!("N({id})\u{fffc}"))).into_owned(),
    });
}

#[test]
fn summaries_are_the_same() {
    replay("summary", |m: &Message| Summaries {
        icon: message_summary(m, &|id| format!(" {id}\u{202e}  x"), PollIcon::Shown),
        bare: message_summary(m, &ToString::to_string, PollIcon::Hidden),
    });
    replay("summary_ranged", |m: &Message| {
        message_summary(m, &ToString::to_string, PollIcon::Shown)
    });
}

#[derive(Debug, Deserialize)]
struct Long {
    lead: usize,
    unit: String,
    times: usize,
    tail: String,
    ranges: Vec<BodyRange>,
}

impl Long {
    fn body(&self) -> String {
        "a".repeat(self.lead) + &self.unit.repeat(self.times) + &self.tail
    }
}

#[derive(Debug, PartialEq, Deserialize)]
struct Capped {
    length: usize,
    ranges: Vec<BodyRange>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Quoting {
    body: Long,
    quote: Option<Long>,
    quote_ranges: bool,
}

#[derive(Debug, PartialEq, Deserialize)]
struct CappedQuote {
    length: usize,
    ranges: Option<Vec<BodyRange>>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct CappedMessage {
    changed: bool,
    body: usize,
    ranges: Vec<BodyRange>,
    quote: Option<CappedQuote>,
}

fn utf16(text: &str) -> usize {
    snowdrop_domain::text::utf16_len(text)
}

#[test]
fn long_bodies_are_cut_the_same() {
    replay("cap_body", |it: &Long| {
        let body = it.body();
        match cap_body(&body, &it.ranges) {
            Some(capped) => Capped {
                length: utf16(capped.body),
                ranges: capped.ranges,
            },
            None => Capped {
                length: utf16(&body),
                ranges: it.ranges.clone(),
            },
        }
    });
    replay("cap_message", |it: &Quoting| {
        let mut message: Message = serde_json::from_str(
            r#"{"id":"a:1","conversationId":"dm:a","authorId":"a","sentAt":1,"receivedAt":1,
                "body":"","ranges":[],"attachments":[],"reactions":[],"status":"read","kind":"normal"}"#,
        )
        .expect("a message");
        message.body = it.body.body();
        message.ranges.clone_from(&it.body.ranges);
        message.quote = it
            .quote
            .as_ref()
            .map(|quote| snowdrop_domain::message::Quote {
                author_id: ContactId::from("a"),
                sent_at: 1,
                text: quote.body(),
                ranges: it.quote_ranges.then(|| quote.ranges.clone()),
                attachments: None,
                sticker: None,
            });
        let changed = cap_message(&mut message);
        CappedMessage {
            changed,
            body: utf16(&message.body),
            ranges: message.ranges,
            quote: message.quote.map(|q| CappedQuote {
                length: utf16(&q.text),
                ranges: q.ranges,
            }),
        }
    });
}
