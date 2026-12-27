//! A body and its ranges as the Markdown someone would type for them, for "Copy as Markdown", to
//! edit a message and to forward it.
//!
//! The text, and every style on something other than a space, comes back through [`parse`]. What
//! Markdown cannot say is widened, never dropped:
//!
//! - a style on part of some code or of a web address covers all of it, so that a spoiler above all
//!   stays hidden;
//! - of bold and italic that cross each other, one goes around the other;
//! - a style on the spaces at the edge of a range is lost, as markers cannot be beside a space.
//!
//! The result is read back. If it is still not the same, only spoilers and code are kept.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::conversation::DraftMention;
use crate::ids::ContactId;
use crate::markdown::{escape, parse, url_at};
use crate::message::{BodyRange, MENTION_PLACEHOLDER, RangeKind, TextStyle};
use crate::segments::{StyleSet, atoms};
use crate::text::{Utf16Text, is_space, is_word_char, trim};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Written {
    pub text: String,
    /// In the order of the text, which has their labels: "@Mira Okafor".
    pub mentions: Vec<DraftMention>,
}

/// The styles with markers around them, the outer ones first where several begin and end together.
const MARKED: [(TextStyle, &str); 4] = [
    (TextStyle::Spoiler, "||"),
    (TextStyle::Strikethrough, "~~"),
    (TextStyle::Bold, "**"),
    (TextStyle::Italic, "*"),
];

/// Settling one thing can unsettle another, but not for long.
const ROUNDS: usize = 12;

pub fn write(body: &str, ranges: &[BodyRange], name_for: &dyn Fn(&ContactId) -> String) -> Written {
    use TextStyle::{Bold, Italic, Monospace, Spoiler};
    let units = units(body, ranges, name_for);
    let all = styles(&TextStyle::ALL);
    let hidden = styles(&[Spoiler, Monospace]);
    // As much as reads back.
    let attempts = [
        (all, false),
        (all.without(styles(&[Italic])), false),
        (all.without(styles(&[Bold])), false),
        (all.without(styles(&[Bold, Italic])), false),
        (hidden, false),
        (hidden, true),
        (styles(&[Spoiler]), true),
    ];
    let mut written = Draft::default();
    for (kept, one_spoiler) in attempts {
        let mut units = units.clone();
        for unit in &mut units {
            unit.styles = unit.styles.only(kept);
        }
        if one_spoiler {
            let is_hidden = |unit: &Unit| unit.styles.contains(Spoiler);
            if let Some(first) = units.iter().position(is_hidden) {
                let last = units.iter().rposition(is_hidden).unwrap_or(first);
                cover(&mut units[first..=last], styles(&[Spoiler]));
            }
        }
        settle(&mut units);
        written = Draft::of(&units);
        if written.reads_as(&units) {
            break;
        }
    }
    Written {
        text: written.text,
        mentions: written.mentions,
    }
}

fn styles(styles: &[TextStyle]) -> StyleSet {
    styles
        .iter()
        .copied()
        .fold(StyleSet::default(), StyleSet::with)
}

fn markers() -> StyleSet {
    styles(&MARKED.map(|(style, _)| style))
}

/// A character of the body. A mention is one, its placeholder.
#[derive(Clone)]
struct Unit {
    c: char,
    styles: StyleSet,
    mention: Option<DraftMention>,
}

impl Unit {
    fn is_code(&self) -> bool {
        self.styles.contains(TextStyle::Monospace)
    }

    fn is_blank(&self) -> bool {
        self.mention.is_none() && is_space(self.c)
    }
}

fn units(body: &str, ranges: &[BodyRange], name_for: &dyn Fn(&ContactId) -> String) -> Vec<Unit> {
    let mut units = Vec::new();
    if body.is_empty() {
        return units;
    }
    let text = Utf16Text::new(body);
    for atom in atoms(&text, ranges) {
        let unit = |c| Unit {
            c,
            styles: atom.styles,
            mention: None,
        };
        if let Some(id) = atom.mention {
            let mention = DraftMention {
                id: id.clone(),
                label: format!("@{}", name_for(id)),
            };
            units.push(Unit {
                mention: Some(mention),
                ..unit(MENTION_PLACEHOLDER)
            });
        } else {
            let chars = text.slice(atom.start, atom.end).chars();
            units.extend(chars.filter(|&c| c != MENTION_PLACEHOLDER).map(unit));
        }
    }
    units
}

// What cannot be written

/// Gives all of `units` these styles too. Says whether that changed any.
fn cover(units: &mut [Unit], more: StyleSet) -> bool {
    let mut changed = false;
    for unit in units {
        let styles = unit.styles.and(more);
        changed |= styles != unit.styles;
        unit.styles = styles;
    }
    changed
}

/// A style on some of `units` is on all of them.
fn widen(units: &mut [Unit]) -> bool {
    let nothing = StyleSet::default();
    let any = units.iter().fold(nothing, |any, unit| any.and(unit.styles));
    cover(units, any.only(markers()))
}

fn settle(units: &mut [Unit]) {
    for _ in 0..ROUNDS {
        let mut changed = false;
        for run in code_runs(units) {
            changed |= widen(&mut units[run]);
        }
        for url in urls(units) {
            changed |= widen(&mut units[url]);
        }
        changed |= uncross(units);
        if !changed {
            return;
        }
    }
}

fn code_runs(units: &[Unit]) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut at = 0;
    for run in units.chunk_by(|a, b| a.is_code() == b.is_code()) {
        if run[0].is_code() {
            runs.push(at..at + run.len());
        }
        at += run.len();
    }
    runs
}

/// What [`parse`] will take for web addresses.
fn urls(units: &[Unit]) -> Vec<Range<usize>> {
    let shown = |unit: &Unit| if unit.is_code() { '`' } else { unit.c };
    let text: String = units.iter().map(shown).collect();
    let mut urls = Vec::new();
    let mut next = 0;
    for (at, (byte, c)) in text.char_indices().enumerate() {
        if at < next || !matches!(c, 'h' | 'H') {
            continue;
        }
        // Where the styles change there will be a marker, not a letter, before it.
        let in_word = at > 0
            && is_word_char(shown(&units[at - 1]))
            && units[at - 1].styles == units[at].styles;
        if in_word {
            continue;
        }
        if let Some(url) = url_at(&text[byte..]) {
            next = at + url.chars().count();
            urls.push(at..next);
        }
    }
    urls
}

/// Bold and italic share a marker, so neither can end inside the other: the later one begins
/// where the earlier does.
fn uncross(units: &mut [Unit]) -> bool {
    use TextStyle::{Bold, Italic};
    let solid: Vec<usize> = (0..units.len())
        .filter(|&at| !units[at].is_blank())
        .collect();
    let runs = |style: TextStyle| {
        let mut runs = Vec::new();
        let mut at = 0;
        for run in solid
            .chunk_by(|&a, &b| units[a].styles.contains(style) == units[b].styles.contains(style))
        {
            if units[run[0]].styles.contains(style) {
                runs.push((at, at + run.len() - 1));
            }
            at += run.len();
        }
        runs
    };
    let (bold, italic) = (runs(Bold), runs(Italic));
    let mut changed = false;
    for &(a, b) in &bold {
        for &(x, y) in &italic {
            if a < x && x <= b && b < y {
                changed |= cover(&mut units[solid[a]..solid[x]], styles(&[Italic]));
            } else if x < a && a <= y && y < b {
                changed |= cover(&mut units[solid[x]..solid[a]], styles(&[Bold]));
            }
        }
    }
    changed
}

// Writing

#[derive(Default)]
struct Draft {
    text: String,
    /// The same with each mention as its placeholder, as [`parse`] will get it.
    plain: String,
    mentions: Vec<DraftMention>,
}

/// What is written in one go: a character, or some code.
struct Token {
    styles: StyleSet,
    blank: bool,
    draft: Draft,
}

fn tokens(units: &[Unit]) -> Vec<Token> {
    let mut literal = vec![false; units.len()];
    for url in urls(units) {
        literal[url].fill(true);
    }
    let mut tokens = Vec::new();
    let mut at = 0;
    for run in units.chunk_by(|a, b| a.is_code() && b.is_code()) {
        let first = &run[0];
        let draft = if first.is_code() {
            let content: String = run.iter().map(|unit| unit.c).collect();
            let mut said = String::new();
            for unit in run {
                match &unit.mention {
                    Some(mention) => said.push_str(&mention.label),
                    None => said.push(unit.c),
                }
            }
            Draft {
                text: code(&content, &said),
                plain: code(&content, &content),
                mentions: run.iter().filter_map(|unit| unit.mention.clone()).collect(),
            }
        } else if let Some(mention) = &first.mention {
            Draft {
                text: mention.label.clone(),
                plain: first.c.to_string(),
                mentions: vec![mention.clone()],
            }
        } else {
            let c = first.c.to_string();
            let text = if literal[at] { c } else { escape(&c) };
            Draft {
                plain: text.clone(),
                text,
                mentions: Vec::new(),
            }
        };
        tokens.push(Token {
            styles: first.styles.only(markers()),
            blank: first.is_blank() && !first.is_code(),
            draft,
        });
        at += run.len();
    }
    tokens
}

/// Code around `content`, which is written as `said`.
fn code(content: &str, said: &str) -> String {
    let runs: BTreeSet<usize> = content
        .split(|c| c != '`')
        .map(str::len)
        .filter(|&length| length > 0)
        .collect();
    let free = |from: usize| {
        let mut lengths = from..=from + runs.len();
        lengths.find(|n| !runs.contains(n)).unwrap_or(from)
    };
    let length = free(1);
    if content.contains('\n') || length >= 3 {
        let fence = "`".repeat(free(3));
        return format!("{fence}\n{said}\n{fence}");
    }
    let fence = "`".repeat(length);
    let needs_room = |c: Option<char>| matches!(c, Some(' ' | '`'));
    let padded = !trim(content).is_empty()
        && (needs_room(content.chars().next()) || needs_room(content.chars().last()));
    let room = if padded { " " } else { "" };
    format!("{fence}{room}{said}{room}{fence}")
}

impl Draft {
    fn of(units: &[Unit]) -> Self {
        let mut tokens = tokens(units);
        let solid: Vec<usize> = (0..tokens.len()).filter(|&at| !tokens[at].blank).collect();
        let styles_at = |k: usize| solid.get(k).map(|&at| tokens[at].styles);
        // What goes before and after each of the solid ones.
        let mut open: Vec<(TextStyle, &str)> = Vec::new();
        let mut around: Vec<(String, String)> = Vec::with_capacity(solid.len());
        for k in 0..solid.len() {
            let here = styles_at(k).unwrap_or_default();
            let goes_on = |style| {
                let after = (k..solid.len()).map_while(styles_at);
                after.take_while(|s| s.contains(style)).count()
            };
            let mut opening: Vec<_> = MARKED
                .into_iter()
                .filter(|(style, _)| here.contains(*style) && open.iter().all(|(o, _)| o != style))
                .collect();
            opening.sort_by_key(|&(style, _)| Reverse(goes_on(style)));
            let before: String = opening.iter().map(|(_, marker)| *marker).collect();
            open.append(&mut opening);

            let next = styles_at(k + 1).unwrap_or_default();
            let stays = open.iter().take_while(|(s, _)| next.contains(*s)).count();
            let closing = open.split_off(stays);
            let after = closing.iter().rev().map(|(_, marker)| *marker).collect();
            around.push((before, after));
        }

        let mut all = Self::default();
        let mut around = around.into_iter();
        for token in &mut tokens {
            let (before, after) = if token.blank {
                Default::default()
            } else {
                around.next().unwrap_or_default()
            };
            all.mark(&before);
            all.text.push_str(&token.draft.text);
            all.plain.push_str(&token.draft.plain);
            all.mentions.append(&mut token.draft.mentions);
            all.mark(&after);
        }
        all
    }

    fn mark(&mut self, marker: &str) {
        self.text.push_str(marker);
        self.plain.push_str(marker);
    }

    /// Whether [`parse`] makes `units` of it. Styles on spaces do not count, but for code.
    fn reads_as(&self, units: &[Unit]) -> bool {
        let parsed = parse(&self.plain);
        if !parsed.body.chars().eq(units.iter().map(|unit| unit.c)) {
            return false;
        }
        let text = Utf16Text::new(&parsed.body);
        let mut read = vec![StyleSet::default(); text.len()];
        for range in &parsed.ranges {
            if let RangeKind::Style(style) = range.kind {
                for styles in &mut read[text.snap(range.start)..text.snap(range.end())] {
                    *styles = styles.with(style);
                }
            }
        }
        let mut at = 0;
        units.iter().all(|unit| {
            let read = read[at];
            at += unit.c.len_utf16();
            let counted = if unit.is_blank() {
                styles(&[TextStyle::Monospace])
            } else {
                styles(&TextStyle::ALL)
            };
            read.only(counted) == unit.styles.only(counted)
        })
    }
}
