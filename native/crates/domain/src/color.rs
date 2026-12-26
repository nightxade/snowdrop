//! A colour and initials for each identity.
//!
//! The colour is a CSS variable, so a theme can retune the hues while everyone keeps their slot.

use crate::text::{graphemes, is_space, uppercase};

pub const AVATAR_HUE_COUNT: u32 = 12;

/// FNV-1a over the UTF-16 units.
pub fn hash_string(value: &str) -> u32 {
    value.encode_utf16().fold(0x811c_9dc5, |hash, unit| {
        (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193)
    })
}

/// The hue slot of an id, from 1.
pub fn avatar_hue_index(id: &str) -> u32 {
    hash_string(id) % AVATAR_HUE_COUNT + 1
}

pub fn color_for_id(id: &str) -> String {
    format!("var(--snowdrop-avatar-{})", avatar_hue_index(id))
}

/// Up to two initials: the first character of the first and last word.
pub fn initials_for(name: &str) -> String {
    let mut words = name.split(is_space).filter(|word| !word.is_empty());
    let Some(first) = words.next() else {
        return "?".to_owned();
    };
    let initials: String = [Some(first), words.next_back()]
        .into_iter()
        .flatten()
        .filter_map(|word| graphemes(word).next())
        .collect();
    uppercase(&initials).into_owned()
}
