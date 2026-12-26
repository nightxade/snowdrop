//! In Signal a mention is a placeholder in the body and a range naming who.

use std::cmp::Reverse;

use crate::ids::ContactId;
use crate::message::{BodyRange, MENTION_PLACEHOLDER, RangeKind};

/// Adds a mention per placeholder, pairing them with `ids` in order. Done after markdown is parsed,
/// which moves the placeholders.
pub fn attach_mentions(body: &str, ranges: &[BodyRange], ids: &[ContactId]) -> Vec<BodyRange> {
    let placeholders = body
        .encode_utf16()
        .zip(0i64..)
        .filter(|&(unit, _)| u32::from(unit) == u32::from(MENTION_PLACEHOLDER))
        .map(|(_, at)| at);
    let mentions = placeholders.zip(ids).map(|(start, id)| BodyRange {
        start,
        length: 1,
        kind: RangeKind::Mention(id.clone()),
    });
    let mut out: Vec<BodyRange> = ranges.iter().cloned().chain(mentions).collect();
    out.sort_by_key(|range| (range.start, Reverse(range.length)));
    out
}

pub fn mentions_of(ranges: &[BodyRange]) -> impl Iterator<Item = &ContactId> {
    ranges.iter().filter_map(BodyRange::mention)
}

pub fn mentions_contact(ranges: &[BodyRange], contact: &ContactId) -> bool {
    mentions_of(ranges).any(|id| id == contact)
}
