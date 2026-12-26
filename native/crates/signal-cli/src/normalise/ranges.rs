//! Body ranges as signal-cli writes and reads them. Offsets are UTF-16 units on both sides.

use snowdrop_domain::ContactId;
use snowdrop_domain::message::{BodyRange, MAX_BODY_RANGES, RangeKind, TextStyle};
use snowdrop_domain::text::utf16_len;

use crate::wire::{Mention, StyleSpan, address};

pub fn style_from_wire(style: &str) -> Option<TextStyle> {
    match style.to_uppercase().as_str() {
        "BOLD" => Some(TextStyle::Bold),
        "ITALIC" => Some(TextStyle::Italic),
        "STRIKETHROUGH" => Some(TextStyle::Strikethrough),
        "MONOSPACE" => Some(TextStyle::Monospace),
        "SPOILER" => Some(TextStyle::Spoiler),
        _ => None,
    }
}

fn style_to_wire(style: TextStyle) -> &'static str {
    match style {
        TextStyle::Bold => "BOLD",
        TextStyle::Italic => "ITALIC",
        TextStyle::Strikethrough => "STRIKETHROUGH",
        TextStyle::Monospace => "MONOSPACE",
        TextStyle::Spoiler => "SPOILER",
    }
}

/// The part of a range inside the body, if any is.
#[allow(
    clippy::cast_possible_truncation,
    reason = "clamped to the body's length"
)]
fn clamp(start: f64, length: f64, body_length: f64) -> Option<(i64, i64)> {
    if start.fract() != 0.0 || length.fract() != 0.0 {
        return None;
    }
    let from = start.max(0.0);
    let to = body_length.min(start + length);
    (to > from).then_some((from as i64, (to - from) as i64))
}

pub(crate) fn sort_ranges(ranges: &mut [BodyRange]) {
    ranges.sort_by(|a, b| a.start.cmp(&b.start).then(b.length.cmp(&a.length)));
}

/// At most [`MAX_BODY_RANGES`], mentions first: losing one changes who a message names. A range
/// past the end of the body is cut to it.
#[allow(
    clippy::cast_precision_loss,
    reason = "a body is far shorter than a float is exact"
)]
pub(crate) fn body_ranges(
    body: &str,
    styles: &[StyleSpan],
    mentions: &[Mention],
    resolve: &dyn Fn(&str) -> String,
) -> Vec<BodyRange> {
    let length = utf16_len(body) as f64;
    let range = |span: (i64, i64), kind| BodyRange {
        start: span.0,
        length: span.1,
        kind,
    };
    let mentions = mentions.iter().filter_map(|m| {
        let id = address(m.uuid.as_ref(), m.number.as_ref(), m.name.as_ref());
        let id = id.filter(|id| !id.is_empty())?;
        let span = clamp(m.start, m.length, length)?;
        Some(range(
            span,
            RangeKind::Mention(ContactId::from(resolve(id))),
        ))
    });
    let styles = styles.iter().filter_map(|t| {
        let style = style_from_wire(&t.style)?;
        Some(range(
            clamp(t.start, t.length, length)?,
            RangeKind::Style(style),
        ))
    });
    let mut out: Vec<BodyRange> = mentions.chain(styles).take(MAX_BODY_RANGES).collect();
    sort_ranges(&mut out);
    out
}

/// The `textStyle` parameter: `["0:4:BOLD", …]`.
pub fn text_style_params(ranges: &[BodyRange]) -> Vec<String> {
    ranges
        .iter()
        .filter_map(|r| match r.kind {
            RangeKind::Style(style) if r.length > 0 => {
                Some(format!("{}:{}:{}", r.start, r.length, style_to_wire(style)))
            }
            _ => None,
        })
        .collect()
}

/// The `mention` parameter: `["5:1:<aci|number>", …]`.
pub fn mention_params(ranges: &[BodyRange]) -> Vec<String> {
    ranges
        .iter()
        .filter(|r| r.length > 0)
        .filter_map(|r| {
            r.mention()
                .map(|id| format!("{}:{}:{id}", r.start, r.length))
        })
        .collect()
}
