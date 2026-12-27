//! The part of a found message that is shown: around the first of what was searched for.

use std::fmt;

use snowdrop_domain::search_text::fold_with_map;
use snowdrop_domain::text::is_space;

/// How long it is, in UTF-16 units, and how much of that comes before what was found.
const LENGTH: usize = 140;
const BEFORE: usize = 36;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Snippet {
    /// In one line.
    pub text: String,
    /// Which characters of it were searched for, in UTF-16 units.
    pub marks: Vec<usize>,
}

impl fmt::Debug for Snippet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Snippet").finish_non_exhaustive()
    }
}

const fn is_high_surrogate(unit: u16) -> bool {
    matches!(unit, 0xd800..=0xdbff)
}

const fn is_low_surrogate(unit: u16) -> bool {
    matches!(unit, 0xdc00..=0xdfff)
}

impl Snippet {
    /// `terms` are folded, as [`snowdrop_domain::search_text::folded_terms`] does.
    pub(crate) fn of(text: &str, terms: &[String]) -> Self {
        let words: Vec<&str> = text.split(is_space).filter(|w| !w.is_empty()).collect();
        let text = words.join(" ");
        let units: Vec<u16> = text.encode_utf16().collect();
        let map = fold_with_map(&text);
        let folded: Vec<u16> = map.folded.encode_utf16().collect();
        // Every place in the text where one of the terms is.
        let found: Vec<(usize, usize)> = terms
            .iter()
            .map(|term| term.encode_utf16().collect::<Vec<_>>())
            .filter(|term| !term.is_empty())
            .flat_map(|term| {
                let places = folded.windows(term.len()).enumerate();
                let places = places.filter(|(_, at)| *at == term).map(|(at, _)| at);
                let span = |at| (map.from[at], map.to[at + term.len() - 1]);
                places.map(span).collect::<Vec<_>>()
            })
            .collect();

        let first = found.iter().map(|(begin, _)| *begin).min();
        let mut start = first.map_or(0, |first| first.saturating_sub(BEFORE));
        if start > 0 {
            let space = units[start..].iter().position(|unit| *unit == 0x20);
            if let Some(space) = space.filter(|space| Some(start + space) < first) {
                start += space + 1;
            }
            if is_low_surrogate(units[start]) {
                start -= 1;
            }
        }
        let mut end = units.len().min(start + LENGTH);
        if end < units.len() && is_high_surrogate(units[end - 1]) {
            end += 1;
        }

        let cut = if start > 0 { "…" } else { "" };
        let rest = if end < units.len() { "…" } else { "" };
        let shown = String::from_utf16_lossy(&units[start..end]);
        let shift = cut.encode_utf16().count();
        let is_marked = |at: &usize| found.iter().any(|(begin, end)| (*begin..*end).contains(at));
        Self {
            text: format!("{cut}{shown}{rest}"),
            marks: (start..end)
                .filter(is_marked)
                .map(|at| at - start + shift)
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use snowdrop_domain::search_text::folded_terms;

    use super::*;

    #[derive(serde::Deserialize)]
    struct Case {
        input: Input,
        output: Vec<(String, bool)>,
    }

    #[derive(serde::Deserialize)]
    struct Input {
        text: String,
        query: String,
    }

    #[test]
    fn the_same_part_is_shown_and_marked_as_on_the_web() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/snippets.json");
        let cases = std::fs::read(file).expect("the golden file");
        let cases: Vec<Case> = serde_json::from_slice(&cases).expect("cases");
        for Case { input, output } in cases {
            let mut wanted = Snippet::default();
            let mut at = 0;
            for (text, is_hit) in output {
                let end = at + text.encode_utf16().count();
                if is_hit {
                    wanted.marks.extend(at..end);
                }
                at = end;
                wanted.text.push_str(&text);
            }
            let found = Snippet::of(&input.text, &folded_terms(&input.query));
            assert_eq!(found.text, wanted.text);
            assert_eq!(found.marks, wanted.marks, "{:?}", input.text);
        }
    }
}
