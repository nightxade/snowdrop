//! What is being typed at the caret that there may be suggestions for.

use icu_properties::CodePointSetData;
use icu_properties::props::{EmojiModifier, ExtendedPictographic, RegionalIndicator};
use snowdrop_domain::text::is_space;

/// The most that is looked for, in characters.
const LONGEST: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// "@sa", for the people in the chat.
    Mention,
    /// ":so", from two characters on.
    Emoji,
    /// "/sh" at the very start, for the commands.
    Command,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Trigger<'a> {
    pub kind: Kind,
    /// Without the "@", ":" or "/".
    pub query: &'a str,
    /// The byte of the "@", ":" or "/".
    pub start: usize,
}

/// Quiet about what is typed.
impl std::fmt::Debug for Trigger<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Trigger").finish_non_exhaustive()
    }
}

/// `before` is the text up to the caret.
pub fn find(before: &str, has_commands: bool) -> Option<Trigger<'_>> {
    command(before)
        .filter(|_| has_commands)
        .or_else(|| mention(before))
        .or_else(|| emoji(before))
}

fn command(before: &str) -> Option<Trigger<'_>> {
    let query = before.strip_prefix('/')?;
    let is_name = query.chars().all(|c| is_name_char(c) && c != '+');
    let begins = !query.starts_with(|c: char| !c.is_ascii_alphabetic());
    (is_name && begins).then_some(Trigger {
        kind: Kind::Command,
        query,
        start: 0,
    })
}

fn mention(before: &str) -> Option<Trigger<'_>> {
    let start = before.rfind('@')?;
    let query = &before[start + 1..];
    let fits = !query.contains(is_space) && query.chars().count() <= LONGEST;
    let begins = before[..start].chars().next_back().is_none_or(opens);
    (fits && begins).then_some(Trigger {
        kind: Kind::Mention,
        query,
        start,
    })
}

/// Not in "10:30" or "http://", but right after an emoji: taking one adds no space.
fn emoji(before: &str) -> Option<Trigger<'_>> {
    let (start, query) = name_at_end(before)?;
    if query.len() < 2 {
        return None;
    }
    let mut rest = &before[..start];
    while !rest
        .chars()
        .next_back()
        .is_none_or(|c| opens(c) || ends_emoji(c))
    {
        let (start, _) = name_at_end(rest.strip_suffix(':')?)?;
        rest = &rest[..start];
    }
    Some(Trigger {
        kind: Kind::Emoji,
        query,
        start,
    })
}

/// The ":name" a text ends with, and where it starts.
fn name_at_end(text: &str) -> Option<(usize, &str)> {
    let rest = text.trim_end_matches(is_name_char);
    let query = &text[rest.len()..];
    let is_name = (1..=LONGEST).contains(&query.len());
    (is_name && rest.ends_with(':')).then(|| (rest.len() - 1, query))
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-')
}

/// What a word may follow right away.
fn opens(c: char) -> bool {
    is_space(c) || matches!(c, '(' | '[' | '{' | '"' | '\'')
}

fn ends_emoji(c: char) -> bool {
    matches!(c, '\u{fe0f}' | '\u{20e3}')
        || CodePointSetData::new::<ExtendedPictographic>().contains(c)
        || CodePointSetData::new::<EmojiModifier>().contains(c)
        || CodePointSetData::new::<RegionalIndicator>().contains(c)
}
