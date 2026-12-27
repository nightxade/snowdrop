//! Bold, italic and struck out, by shortcut.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Struck,
}

/// What to put in place of a part of the text, and what is selected then. All in bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct Replace {
    pub place: Range<usize>,
    pub with: String,
    pub selected: Range<usize>,
}

/// Quiet about the text.
impl std::fmt::Debug for Replace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Replace").finish_non_exhaustive()
    }
}

impl Mark {
    fn sign(self) -> &'static str {
        match self {
            Self::Bold => "**",
            Self::Italic => "*",
            Self::Struck => "~~",
        }
    }

    /// Puts the mark around what is selected, or takes it off if it is there.
    pub fn around(self, text: &str, selected: Range<usize>) -> Replace {
        let sign = self.sign();
        let Range { start, end } = selected;
        let inside = &text[start..end];
        if text[..start].ends_with(sign) && text[end..].starts_with(sign) {
            let start = start - sign.len();
            return Replace {
                place: start..end + sign.len(),
                with: inside.to_owned(),
                selected: start..start + inside.len(),
            };
        }
        Replace {
            place: start..end,
            with: format!("{sign}{inside}{sign}"),
            selected: start + sign.len()..end + sign.len(),
        }
    }
}
