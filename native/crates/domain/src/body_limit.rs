//! The most text one message may carry. Signal's clients stop at this, but nothing on the way here
//! enforces it, so text is cut where it enters and where a stored message is read back.

use crate::message::{BodyRange, Message, Quote};
use crate::text::{graphemes, utf16_len};

/// UTF-8 bytes.
pub const MAX_BODY_BYTES: usize = 64 * 1024;

/// How far around the cut, in UTF-16 units, a character boundary is looked for.
const WINDOW: usize = 128;

/// Where a body over the limit is cut: before a whole user-perceived character if one starts near.
fn cut(body: &str) -> usize {
    let mut end = MAX_BODY_BYTES;
    while !body.is_char_boundary(end) {
        end -= 1;
    }

    // Only the text around the cut is segmented, so a run longer than the window counts from its
    // edge. A window that would start inside a surrogate pair has half a character there, which
    // segments like any ordinary one: U+FFFD stands for it.
    let (mut from, mut units, mut half) = (end, 0, "");
    for (at, c) in body[..end].char_indices().rev() {
        if units >= WINDOW {
            break;
        }
        units += c.len_utf16();
        (from, half) = if units > WINDOW {
            (at + c.len_utf8(), "\u{fffd}")
        } else {
            (at, "")
        };
    }
    let mut after = 0;
    let to = body[end..]
        .char_indices()
        .find(|&(_, c)| {
            let full = after >= WINDOW;
            after += c.len_utf16();
            full
        })
        .map_or(body.len(), |(at, _)| end + at);

    let window = [half, &body[from..to]].concat();
    let boundary = graphemes(&window)
        .scan(0, |next, grapheme| {
            let start = *next;
            *next += grapheme.len();
            Some(start)
        })
        .take_while(|&start| start <= half.len() + (end - from))
        .last();
    match boundary {
        Some(start) if start > 0 => from + start - half.len(),
        _ => end,
    }
}

/// A body cut to the limit, and its ranges kept inside it.
#[derive(Debug)]
pub struct Capped<'a> {
    pub body: &'a str,
    pub ranges: Vec<BodyRange>,
}

/// `None` when the body is within the limit. A style is shortened; a mention that no longer fits
/// whole is dropped.
pub fn cap_body<'a>(body: &'a str, ranges: &[BodyRange]) -> Option<Capped<'a>> {
    if body.len() <= MAX_BODY_BYTES {
        return None;
    }
    let body = &body[..cut(body)];
    let end = i64::try_from(utf16_len(body)).unwrap_or(i64::MAX);
    let ranges = ranges
        .iter()
        .filter(|range| range.start < end && (range.end() <= end || range.mention().is_none()))
        .map(|range| BodyRange {
            length: range.length.min(end - range.start),
            ..range.clone()
        })
        .collect();
    Some(Capped { body, ranges })
}

fn cap_quote(quote: &mut Quote) -> bool {
    let ranges = quote.ranges.as_deref().unwrap_or_default();
    let Some(capped) = cap_body(&quote.text, ranges) else {
        return false;
    };
    let length = capped.body.len();
    if quote.ranges.is_some() {
        quote.ranges = Some(capped.ranges);
    }
    quote.text.truncate(length);
    true
}

/// Caps the body and the quoted text; says whether either was over.
pub fn cap_message(message: &mut Message) -> bool {
    let quoted = message.quote.as_mut().is_some_and(cap_quote);
    let Some(capped) = cap_body(&message.body, &message.ranges) else {
        return quoted;
    };
    let length = capped.body.len();
    message.ranges = capped.ranges;
    message.body.truncate(length);
    true
}
