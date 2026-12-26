//! What Signal accepts in your own profile: a character count and a UTF-8 byte count, whichever
//! runs out first.

use crate::groups::single_line;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldLimit {
    pub graphemes: usize,
    pub bytes: usize,
}

pub const NAME_LIMIT: FieldLimit = FieldLimit {
    graphemes: 26,
    bytes: 128,
};
pub const ABOUT_LIMIT: FieldLimit = FieldLimit {
    graphemes: 140,
    bytes: 512,
};

/// Longest side of a profile photo, in pixels.
pub const PROFILE_AVATAR_MAX_SIDE: u32 = 512;

/// A name as saved: trimmed, on one line.
pub fn normalize_profile_text(text: &str) -> String {
    single_line(text)
}
