//! Text as the rest of Signal counts it.
//!
//! Signal's offsets are in UTF-16 units, so the model keeps them that way ([`Utf16Text`] turns them
//! into places in a Rust string). The character classes are those the rules were written with.

use std::borrow::Cow;

use icu_casemap::CaseMapper;
use icu_locale_core::LanguageIdentifier;
use icu_properties::props::{
    EmojiModifier, ExtendedPictographic, GeneralCategory, GeneralCategoryGroup as Categories,
};
use icu_properties::{CodePointMapData, CodePointSetData};
use icu_segmenter::GraphemeClusterSegmenter;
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

/// A letter or a number of any script, also outside the basic plane.
/// An accent and the like, which belongs to the letter before it.
pub fn is_mark(c: char) -> bool {
    c.general_category_group() == GeneralCategoryGroup::Mark
}

pub fn is_letter_or_number(c: char) -> bool {
    matches!(
        c.general_category_group(),
        GeneralCategoryGroup::Letter | GeneralCategoryGroup::Number
    )
}

/// White space removed from both ends, as [`is_space`] counts it.
pub fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// Lowercase by Unicode's default rules, whatever the system's language.
pub fn lowercase(text: &str) -> Cow<'_, str> {
    CaseMapper::new().lowercase_to_string(text, &LanguageIdentifier::UNKNOWN)
}

/// Uppercase by Unicode's default rules.
pub fn uppercase(text: &str) -> Cow<'_, str> {
    CaseMapper::new().uppercase_to_string(text, &LanguageIdentifier::UNKNOWN)
}

/// User-perceived characters (an emoji with modifiers counts once).
pub fn graphemes(text: &str) -> impl Iterator<Item = &str> {
    let mut ends = GraphemeClusterSegmenter::new().segment_str(text).skip(1);
    let mut start = 0;
    std::iter::from_fn(move || {
        let end = ends.next()?;
        let grapheme = &text[start..end];
        start = end;
        Some(grapheme)
    })
}

/// The longest start of `text` that fits both limits, cut on a whole user-perceived character.
pub fn truncate_to_limits(text: &str, max_bytes: usize, max_graphemes: usize) -> &str {
    let end = graphemes(text)
        .take(max_graphemes)
        .scan(0, |end, grapheme| {
            *end += grapheme.len();
            Some(*end)
        })
        .take_while(|&end| end <= max_bytes)
        .last()
        .unwrap_or(0);
    &text[..end]
}

/// Controls that reorder or hide the text around them.
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// For anything built from a string someone else chose.
pub fn strip_bidi_controls(text: &str) -> Cow<'_, str> {
    if text.contains(is_bidi_control) {
        Cow::Owned(text.chars().filter(|&c| !is_bidi_control(c)).collect())
    } else {
        Cow::Borrowed(text)
    }
}

/// Characters with no glyph of their own, which a name can hide behind or pad with.
fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180e}' | '\u{200b}'
            | '\u{2060}'..='\u{2064}' | '\u{206a}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
    )
}

fn joins_emoji(c: char) -> bool {
    c == '\u{fe0f}'
        || CodePointSetData::new::<ExtendedPictographic>().contains(c)
        || CodePointSetData::new::<EmojiModifier>().contains(c)
}

fn is_letter_or_mark(c: char) -> bool {
    let category = CodePointMapData::<GeneralCategory>::new().get(c);
    Categories::Letter.contains(category) || Categories::Mark.contains(category)
}

/// Text from another person with everything that could spoof or blank it removed. A joiner stays
/// only where spelling or an emoji needs it.
pub fn strip_invisible(text: &str) -> String {
    let chars: Vec<char> = text
        .chars()
        .filter(|&c| !is_bidi_control(c) && !is_invisible(c))
        .collect();
    let kept = |at: usize, c: char| {
        let fits: fn(char) -> bool = match c {
            '\u{200d}' => joins_emoji,
            '\u{200c}' => is_letter_or_mark,
            _ => return true,
        };
        at > 0 && fits(chars[at - 1]) && chars.get(at + 1).is_some_and(|&after| fits(after))
    };
    chars
        .iter()
        .enumerate()
        .filter_map(|(at, &c)| kept(at, c).then_some(c))
        .collect()
}
