//! What may stand as a reaction: one emoji and nothing else. Anything more is free text from a
//! sender, which would paint over the conversation.

use icu_properties::CodePointSetData;
use icu_properties::props::{EmojiComponent, ExtendedPictographic, RegionalIndicator};

use crate::text::{graphemes, utf16_len};

/// Longest reaction, in UTF-16 units; a family or a flag with tags is under 30.
pub const MAX_REACTION_UNITS: usize = 32;

pub fn is_reaction_emoji(text: &str) -> bool {
    !text.is_empty()
        && utf16_len(text) <= MAX_REACTION_UNITS
        && graphemes(text).nth(1).is_none()
        && (is_pictograph(text) || is_flag(text) || is_keycap(text))
}

/// A pictograph with its modifiers and joined parts; a text-style one counts, as phones send it.
fn is_pictograph(text: &str) -> bool {
    let pictograph = CodePointSetData::new::<ExtendedPictographic>();
    let component = CodePointSetData::new::<EmojiComponent>();
    let mut chars = text.chars();
    chars.next().is_some_and(|c| pictograph.contains(c))
        && chars.all(|c| component.contains(c) || pictograph.contains(c))
}

/// Two regional indicators.
fn is_flag(text: &str) -> bool {
    let indicator = CodePointSetData::new::<RegionalIndicator>();
    text.chars().count() == 2 && text.chars().all(|c| indicator.contains(c))
}

/// Digits, `#` and `*` are emoji only with the keycap.
fn is_keycap(text: &str) -> bool {
    text.strip_prefix(|c: char| c.is_ascii_digit() || c == '#' || c == '*')
        .is_some_and(|rest| rest.strip_prefix('\u{fe0f}').unwrap_or(rest) == "\u{20e3}")
}
