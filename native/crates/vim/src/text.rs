//! A text as Vim's keys see it: characters as people count them, so that a family of emoji or a
//! flag is one, in lines. Places are numbers of characters; outside they are UTF-16 offsets.

use std::ops::Range;

use snowdrop_domain::text::{graphemes, is_letter_or_number, is_space, utf16_len};
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

/// What words are made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    /// Letters, digits and `_`.
    Word,
    Other,
}

#[derive(Clone, Copy, Debug)]
struct Start {
    byte: usize,
    unit: usize,
}

#[derive(Clone, Debug)]
pub struct Text {
    written: String,
    /// Where each character starts, and the end.
    starts: Vec<Start>,
    /// The first character of each line.
    lines: Vec<usize>,
}

impl Default for Text {
    fn default() -> Self {
        Self::from(String::new())
    }
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        let mut at = Start { byte: 0, unit: 0 };
        let (mut starts, mut lines) = (vec![at], vec![0]);
        for character in graphemes(&text) {
            at.byte += character.len();
            at.unit += utf16_len(character);
            starts.push(at);
            if character == "\n" {
                lines.push(starts.len() - 1);
            }
        }
        Self {
            written: text,
            starts,
            lines,
        }
    }
}

impl Text {
    pub fn as_str(&self) -> &str {
        &self.written
    }

    /// How many characters it has.
    pub fn len(&self) -> usize {
        self.starts.len() - 1
    }

    pub fn get(&self, at: usize) -> Option<&str> {
        (at < self.len()).then(|| self.slice(at..at + 1))
    }

    pub fn is(&self, at: usize, character: &str) -> bool {
        self.get(at) == Some(character)
    }

    /// With `big`, as `W` has it, all but blanks make words.
    pub fn class(&self, at: usize, big: bool) -> Class {
        let Some(first) = self.get(at).and_then(|character| character.chars().next()) else {
            return Class::Blank;
        };
        let is_mark = first.general_category_group() == GeneralCategoryGroup::Mark;
        if is_space(first) {
            Class::Blank
        } else if big || first == '_' || is_mark || is_letter_or_number(first) {
            Class::Word
        } else {
            Class::Other
        }
    }

    pub fn is_blank(&self, at: usize) -> bool {
        self.class(at, false) == Class::Blank
    }

    pub fn offset(&self, at: usize) -> usize {
        self.starts[at.min(self.len())].unit
    }

    /// The character an offset is in.
    pub fn at_offset(&self, offset: usize) -> usize {
        self.starts.partition_point(|start| start.unit <= offset) - 1
    }

    /// The byte an offset is at. One in the middle of a character, which only a caret can be, is
    /// kept there.
    pub fn byte_of(&self, offset: usize) -> usize {
        let start = self.starts[self.at_offset(offset)];
        let mut unit = start.unit;
        let rest = self.written[start.byte..].char_indices();
        rest.map(|(byte, c)| {
            let here = unit;
            unit += c.len_utf16();
            (here, start.byte + byte)
        })
        .find(|(unit, _)| *unit >= offset)
        .map_or(self.written.len(), |(_, byte)| byte)
    }

    pub fn slice(&self, part: Range<usize>) -> &str {
        let end = self.len();
        let [from, to] = [part.start, part.end].map(|at| self.starts[at.min(end)].byte);
        &self.written[from..to]
    }

    /// The text with something else in place of a part.
    pub fn with(&self, part: Range<usize>, instead: &str) -> Self {
        let end = self.len();
        let [from, to] = [part.start, part.end].map(|at| self.starts[at.min(end)].byte);
        Self::from([&self.written[..from], instead, &self.written[to..]].concat())
    }

    pub fn last_line(&self) -> usize {
        self.lines.len() - 1
    }

    pub fn line_of(&self, at: usize) -> usize {
        self.lines.partition_point(|start| *start <= at) - 1
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.lines[line.min(self.last_line())]
    }

    /// One past its last character.
    pub fn line_end(&self, line: usize) -> usize {
        self.lines.get(line + 1).map_or(self.len(), |next| next - 1)
    }

    /// The last character of a line, or its start if it has none.
    pub fn line_last(&self, line: usize) -> usize {
        let last = self.line_end(line).saturating_sub(1);
        last.max(self.line_start(line))
    }

    pub fn first_non_blank(&self, line: usize) -> usize {
        let mut line = self.line_start(line)..self.line_end(line);
        let end = line.end;
        line.find(|at| !self.is_blank(*at)).unwrap_or(end)
    }

    /// Where a block cursor may rest: on a character, or on the start of an empty line.
    pub fn rest(&self, at: usize) -> usize {
        let line = self.line_of(at.min(self.len()));
        at.min(self.line_last(line)).max(self.line_start(line))
    }

    /// The lines that a part touches.
    pub fn lines_of(&self, part: &Range<usize>) -> (usize, usize) {
        let last = part.end.saturating_sub(1).max(part.start);
        (self.line_of(part.start), self.line_of(last))
    }

    /// From the start of one line to the end of another.
    pub fn whole_lines(&self, (first, last): (usize, usize)) -> Range<usize> {
        self.line_start(first)..self.line_end(last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_family_is_one_character() {
        let text = Text::from("a👨‍👩‍👧b🇫🇷\nx".to_owned());
        assert_eq!(text.len(), 6);
        assert_eq!(text.get(1), Some("👨‍👩‍👧"));
        assert_eq!(text.last_line(), 1);
        assert_eq!(text.at_offset(text.offset(2)), 2);
        assert_eq!(text.at_offset(2), 1, "in the middle of one");
        assert_eq!(text.at_offset(999), 6);
        assert_eq!(text.byte_of(3), 5, "in the middle of one");
    }

    #[test]
    fn an_empty_text_has_a_line() {
        let text = Text::default();
        assert_eq!((text.len(), text.last_line(), text.line_end(0)), (0, 0, 0));
        assert_eq!(text.rest(3), 0);
    }
}
