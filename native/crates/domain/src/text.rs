//! Text as the rest of Signal counts it.
//!
//! Signal's offsets are in UTF-16 units, so the model keeps them that way ([`Utf16Text`] turns them
//! into places in a Rust string). The character classes are those the rules were written with.

use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

/// Length in UTF-16 units.
pub fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// A string that can be cut at UTF-16 offsets.
#[derive(Debug)]
pub struct Utf16Text<'a> {
    text: &'a str,
    /// For each UTF-16 unit, and the end, the byte its character starts at. The second half of a
    /// surrogate pair has `None`.
    bytes: Vec<Option<usize>>,
}

impl<'a> Utf16Text<'a> {
    pub fn new(text: &'a str) -> Self {
        let mut bytes = Vec::with_capacity(text.len() + 1);
        for (at, c) in text.char_indices() {
            bytes.push(Some(at));
            if c.len_utf16() == 2 {
                bytes.push(None);
            }
        }
        bytes.push(Some(text.len()));
        Self { text, bytes }
    }

    pub fn len(&self) -> usize {
        self.bytes.len() - 1
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// `offset` brought inside the text, and past a surrogate pair it falls in the middle of.
    pub fn snap(&self, offset: i64) -> usize {
        let offset = usize::try_from(offset.max(0))
            .unwrap_or(usize::MAX)
            .min(self.len());
        if self.bytes[offset].is_some() {
            offset
        } else {
            offset + 1
        }
    }

    /// The text between two offsets from [`Self::snap`].
    pub fn slice(&self, start: usize, end: usize) -> &'a str {
        match (self.bytes[start], self.bytes[end]) {
            (Some(start), Some(end)) => &self.text[start..end],
            _ => "",
        }
    }
}

/// White space as in JavaScript's `\s`: with the byte-order mark, without U+0085.
pub fn is_space(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

/// Punctuation or a symbol. The rules looked at single UTF-16 units, so a character outside the
/// basic plane (an emoji) is neither this nor a word character.
pub fn is_punctuation(c: char) -> bool {
    c.len_utf16() == 1
        && matches!(
            c.general_category_group(),
            GeneralCategoryGroup::Punctuation | GeneralCategoryGroup::Symbol
        )
}

/// A letter or a number (see [`is_punctuation`] about emoji).
pub fn is_word_char(c: char) -> bool {
    c.len_utf16() == 1
        && matches!(
            c.general_category_group(),
            GeneralCategoryGroup::Letter | GeneralCategoryGroup::Number
        )
}
