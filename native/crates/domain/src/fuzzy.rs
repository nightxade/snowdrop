//! Fuzzy matching for the quick switcher: the query as a subsequence of a short label, rewarding
//! a match at the start, at word starts and in a row, and penalising gaps.

use std::iter;

use icu_normalizer::DecomposingNormalizerBorrowed;
use icu_properties::CodePointMapData;
use icu_properties::props::{GeneralCategory, GeneralCategoryGroup};

use crate::text::{is_space, lowercase, trim};

#[derive(Clone, Debug, PartialEq)]
pub struct FuzzyMatch {
    pub score: f64,
    /// Where each matched character is in the candidate, in UTF-16 units.
    pub indices: Vec<usize>,
}

const MATCH: f64 = 1.0;
const CONSECUTIVE: f64 = 5.0;
const WORD_START: f64 = 8.0;
const FIRST_CHAR: f64 = 10.0;
const GAP: f64 = 3.0;
const EXACT: f64 = 100.0;
const PREFIX: f64 = 30.0;

/// One character without case or marks. A Hangul syllable becomes several code points, and so
/// matches no single one.
fn fold(c: char) -> String {
    let marks = CodePointMapData::<GeneralCategory>::new();
    let base: String = DecomposingNormalizerBorrowed::new_nfd()
        .normalize_iter(iter::once(c))
        .filter(|&c| !GeneralCategoryGroup::Mark.contains(marks.get(c)))
        .collect();
    lowercase(&base).into_owned()
}

/// Whether a word starts after `previous`: a separator, or camelCase.
fn is_boundary(previous: char, c: char) -> bool {
    let changes = |text: &str, to: &str| text != to;
    let (mut a, mut b) = ([0; 4], [0; 4]);
    let (previous_str, c_str) = (previous.encode_utf8(&mut a), c.encode_utf8(&mut b));
    is_space(previous)
        || "-_./#@:".contains(previous)
        || (!changes(previous_str, &lowercase(previous_str)) && changes(c_str, &lowercase(c_str)))
}

struct Candidate {
    folded: String,
    at: usize,
    bonus: f64,
}

/// The best score of a query character at one candidate position, and where the one before it was.
#[derive(Clone, Copy)]
struct Cell {
    score: f64,
    previous: Option<usize>,
}

/// For each position, the best cell at or before it, and where that is.
fn running_best(row: &[Option<Cell>]) -> Vec<Option<(f64, usize)>> {
    row.iter()
        .enumerate()
        .scan(None, |best: &mut Option<(f64, usize)>, (j, cell)| {
            if let Some(cell) = cell
                && best.is_none_or(|(score, _)| cell.score > score)
            {
                *best = Some((cell.score, j));
            }
            Some(*best)
        })
        .collect()
}

/// The best match of `query` in `candidate`, or `None` if it is not a subsequence of it.
///
/// Dynamic programming over (query character, candidate position): unlike a greedy scan it never
/// commits to an early word start that leaves the rest unmatchable.
pub fn fuzzy_match(query: &str, candidate: &str) -> Option<FuzzyMatch> {
    let query: String = trim(query).chars().map(fold).collect();
    let wanted: Vec<char> = query.chars().collect();
    if wanted.is_empty() {
        return Some(FuzzyMatch {
            score: 0.0,
            indices: Vec::new(),
        });
    }

    let mut chars = Vec::new();
    let mut at = 0;
    let mut previous = None;
    for c in candidate.chars() {
        let first = if chars.is_empty() { FIRST_CHAR } else { 0.0 };
        let word = if previous.is_none_or(|p| is_boundary(p, c)) {
            WORD_START
        } else {
            0.0
        };
        chars.push(Candidate {
            folded: fold(c),
            at,
            bonus: first + word,
        });
        at += c.len_utf16();
        previous = Some(c);
    }
    if wanted.len() > chars.len() {
        return None;
    }

    let mut rows: Vec<Vec<Option<Cell>>> = Vec::with_capacity(wanted.len());
    let mut before: Vec<Option<(f64, usize)>> = Vec::new();
    for (i, &c) in wanted.iter().enumerate() {
        let mut row: Vec<Option<Cell>> = vec![None; chars.len()];
        for (j, candidate) in chars.iter().enumerate().skip(i) {
            let mut folded = candidate.folded.chars();
            if folded.next() != Some(c) || folded.next().is_some() {
                continue;
            }
            let base = MATCH + candidate.bonus;
            let Some(last) = rows.last() else {
                row[j] = Some(Cell {
                    score: base,
                    previous: None,
                });
                continue;
            };
            let consecutive = j
                .checked_sub(1)
                .and_then(|k| Some((last[k]?.score + CONSECUTIVE, Some(k))));
            let gapped = j
                .checked_sub(2)
                .and_then(|k| before[k])
                .map(|(score, k)| (score - GAP, Some(k)));
            let from = match (consecutive, gapped) {
                (Some(a), Some(b)) if a.0 >= b.0 => Some(a),
                (a, b) => b.or(a),
            };
            row[j] = from.map(|(score, previous)| Cell {
                score: base + score,
                previous,
            });
        }
        before = running_best(&row);
        rows.push(row);
    }

    let (mut score, end) = (*before.last()?)?;
    let mut positions: Vec<usize> = rows
        .iter()
        .rev()
        .scan(Some(end), |next, row| {
            let j = (*next)?;
            *next = row[j].and_then(|cell| cell.previous);
            Some(j)
        })
        .collect();
    positions.reverse();

    let folded: String = chars.iter().map(|c| c.folded.as_str()).collect();
    if folded == query {
        score += EXACT;
    } else if folded.starts_with(&query) {
        score += PREFIX;
    }
    // Shorter candidates first when all else is equal.
    #[allow(clippy::cast_precision_loss, reason = "a label's length is small")]
    let length = chars.len() as f64;
    score -= length * 0.01;

    Some(FuzzyMatch {
        score,
        indices: positions.iter().map(|&j| chars[j].at).collect(),
    })
}

/// The items that match, best first; equal scores keep their order.
pub fn fuzzy_filter<'a, T>(
    query: &str,
    items: &'a [T],
    to_text: impl Fn(&'a T) -> &'a str,
) -> Vec<(&'a T, FuzzyMatch)> {
    let mut hits: Vec<(&T, FuzzyMatch)> = items
        .iter()
        .filter_map(|item| Some((item, fuzzy_match(query, to_text(item))?)))
        .collect();
    hits.sort_by(|a, b| b.1.score.total_cmp(&a.1.score));
    hits
}
