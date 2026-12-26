//! What a search compares: text folded so that case, diacritics and Unicode forms do not matter,
//! and a message as it reads on screen.

use std::borrow::Cow;
use std::collections::BTreeMap;

use icu_normalizer::DecomposingNormalizerBorrowed;

use crate::ids::ContactId;
use crate::message::{MENTION_PLACEHOLDER, Message};
use crate::text::{is_space, lowercase, utf16_len};

/// One code point, decomposed, its combining diacritics dropped, lowercased. Folding code point by
/// code point lets [`fold_with_map`] say where each piece came from.
fn fold_char(c: char) -> String {
    if c.is_ascii() {
        return c.to_ascii_lowercase().to_string();
    }
    let base: String = DecomposingNormalizerBorrowed::new_nfd()
        .normalize_iter(std::iter::once(c))
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect();
    lowercase(&base).into_owned()
}

/// `text` for matching: "cafe" finds "Café", however the accent was typed.
pub fn fold_text(text: &str) -> String {
    if text.is_ascii() {
        text.to_ascii_lowercase()
    } else {
        text.chars().map(fold_char).collect()
    }
}

/// Folded text, and for each of its UTF-16 units the span of the original it came from.
#[derive(Debug, Default)]
pub struct FoldMap {
    pub folded: String,
    pub from: Vec<usize>,
    pub to: Vec<usize>,
}

pub fn fold_with_map(text: &str) -> FoldMap {
    let mut out = FoldMap::default();
    let mut at = 0;
    for c in text.chars() {
        let piece = fold_char(c);
        let end = at + c.len_utf16();
        // A dropped accent belongs to the letter before it: marking that letter marks it.
        if piece.is_empty()
            && let Some(&last) = out.from.last()
        {
            let letter = out
                .from
                .iter()
                .rev()
                .take_while(|&&from| from == last)
                .count();
            let first = out.to.len() - letter;
            out.to[first..].fill(end);
        }
        for _ in 0..utf16_len(&piece) {
            out.from.push(at);
            out.to.push(end);
        }
        out.folded.push_str(&piece);
        at = end;
    }
    out
}

/// The words of a query, folded: a message must contain each of them.
pub fn folded_terms(query: &str) -> Vec<String> {
    fold_text(query)
        .split(is_space)
        .filter(|term| !term.is_empty())
        .map(str::to_owned)
        .collect()
}

/// What a message reads as: its body with each mention as `@name`, or a poll's question when it
/// has no body. Without `name_for`, mentions stay as stored.
pub fn displayed_text<'a>(
    message: &'a Message,
    name_for: Option<&dyn Fn(&ContactId) -> String>,
) -> Cow<'a, str> {
    if message.body.is_empty()
        && let Some(poll) = &message.poll
    {
        return Cow::Borrowed(&poll.question);
    }
    let body = &message.body;
    let Some(name_for) = name_for.filter(|_| body.contains(MENTION_PLACEHOLDER)) else {
        return Cow::Borrowed(body);
    };
    // One mention per placeholder: the first range wins, as when the message is drawn.
    let mut mentions: BTreeMap<i64, &ContactId> = BTreeMap::new();
    for range in &message.ranges {
        if let Some(id) = range.mention() {
            mentions.entry(range.start).or_insert(id);
        }
    }
    let mut out = String::with_capacity(body.len());
    let mut at = 0i64;
    for c in body.chars() {
        match mentions.get(&at) {
            Some(id) if c == MENTION_PLACEHOLDER => {
                out.push('@');
                out.push_str(&name_for(id));
            }
            _ => out.push(c),
        }
        at += if c.len_utf16() == 2 { 2 } else { 1 };
    }
    Cow::Owned(out)
}
