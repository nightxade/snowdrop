//! A body and its ranges as a tree to draw.
//!
//! Ranges come from the network: they may overlap in any way, lie outside the body or cut a
//! character in half. Here they become a well-nested tree, nested so that it has few elements.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::ids::ContactId;
use crate::message::{BodyRange, MAX_BODY_RANGES, MENTION_PLACEHOLDER, RangeKind, TextStyle};
use crate::text::Utf16Text;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum Segment {
    Text {
        text: String,
    },
    Style {
        style: TextStyle,
        children: Vec<Segment>,
    },
    /// `text` is what the mention covers, usually the placeholder.
    Mention {
        mention_id: ContactId,
        text: String,
    },
}

/// What a spoiler reads as where it can't be revealed (previews, notifications, quotes).
pub const SPOILER_MASK: &str = "▒▒▒▒";

/// The segments of a message.
pub fn segments(body: &str, ranges: &[BodyRange]) -> Vec<Segment> {
    if body.is_empty() {
        return Vec::new();
    }
    let text = Utf16Text::new(body);
    let atoms = atoms(&text, ranges);
    build(&text, &atoms, StyleSet::default())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spoilers {
    Show,
    /// For wherever a message is shown outside itself.
    Mask,
}

/// The body as plain text, with mentions as `@name`. A placeholder nobody is mentioned by is dropped.
pub fn plain_text(
    body: &str,
    ranges: &[BodyRange],
    name_for: &dyn Fn(&ContactId) -> String,
    spoilers: Spoilers,
) -> String {
    fn walk(
        segments: &[Segment],
        name_for: &dyn Fn(&ContactId) -> String,
        spoilers: Spoilers,
        out: &mut String,
    ) {
        for segment in segments {
            match segment {
                Segment::Text { text } => {
                    out.extend(text.chars().filter(|&c| c != MENTION_PLACEHOLDER));
                }
                Segment::Mention { mention_id, .. } => {
                    out.push('@');
                    out.push_str(&name_for(mention_id));
                }
                Segment::Style {
                    style: TextStyle::Spoiler,
                    ..
                } if spoilers == Spoilers::Mask => {
                    out.push_str(SPOILER_MASK);
                }
                Segment::Style { children, .. } => walk(children, name_for, spoilers, out),
            }
        }
    }
    let mut out = String::with_capacity(body.len());
    walk(&segments(body, ranges), name_for, spoilers, &mut out);
    out
}

/// A range known to be inside the body and to cut no character.
struct CleanRange<'a> {
    start: usize,
    end: usize,
    kind: &'a RangeKind,
}

fn clean<'a>(text: &Utf16Text<'_>, ranges: &'a [BodyRange]) -> Vec<CleanRange<'a>> {
    let mut out: Vec<CleanRange<'a>> = Vec::new();
    // Where the mentions taken so far are, in order. They never overlap.
    let mut mentions: Vec<(usize, usize)> = Vec::new();
    for range in ranges {
        if out.len() >= MAX_BODY_RANGES {
            break;
        }
        let (start, end) = (text.snap(range.start), text.snap(range.end()));
        if end <= start {
            continue;
        }
        if range.mention().is_some() {
            // The first of two overlapping mentions wins.
            let at = mentions.partition_point(|mention| mention.0 < start);
            let hits_before = at > 0 && mentions[at - 1].1 > start;
            let hits_after = mentions.get(at).is_some_and(|mention| mention.0 < end);
            if hits_before || hits_after {
                continue;
            }
            mentions.insert(at, (start, end));
        }
        out.push(CleanRange {
            start,
            end,
            kind: &range.kind,
        });
    }
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StyleSet(u8);

impl StyleSet {
    pub(crate) fn with(self, style: TextStyle) -> Self {
        Self(self.0 | 1 << style as u8)
    }

    pub(crate) fn contains(self, style: TextStyle) -> bool {
        self.0 & (1 << style as u8) != 0
    }

    pub(crate) fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(crate) fn only(self, others: Self) -> Self {
        Self(self.0 & others.0)
    }

    pub(crate) fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// A piece no range starts or ends inside of.
pub(crate) struct Atom<'a> {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) styles: StyleSet,
    pub(crate) mention: Option<&'a ContactId>,
}

/// The pieces of a body that is not empty.
pub(crate) fn atoms<'a>(text: &Utf16Text<'_>, ranges: &'a [BodyRange]) -> Vec<Atom<'a>> {
    cut(text, &clean(text, ranges))
}

/// Cuts the body wherever a range starts or ends, except inside a mention.
fn cut<'a>(text: &Utf16Text<'_>, ranges: &[CleanRange<'a>]) -> Vec<Atom<'a>> {
    let mut mentions: Vec<(usize, usize)> = ranges
        .iter()
        .filter(|range| matches!(range.kind, RangeKind::Mention(_)))
        .map(|range| (range.start, range.end))
        .collect();
    mentions.sort_unstable();
    let inside_mention = |at: usize| {
        let after = mentions.partition_point(|mention| mention.0 < at);
        after > 0 && at < mentions[after - 1].1
    };

    let points: Vec<usize> = [0, text.len()]
        .into_iter()
        .chain(
            ranges
                .iter()
                .flat_map(|range| [range.start, range.end])
                .filter(|&at| !inside_mention(at)),
        )
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let count = points.len() - 1;

    // Each range covers one run of atoms: note where each style begins and ends, then sweep.
    let mut changes = vec![[0i32; TextStyle::ALL.len()]; count + 1];
    let mut mention_at: Vec<Option<&'a ContactId>> = vec![None; count];
    for range in ranges {
        let first = points.partition_point(|&at| at < range.start);
        let last = points
            .partition_point(|&at| at <= range.end)
            .saturating_sub(1)
            .min(count);
        if first >= last {
            continue;
        }
        match range.kind {
            RangeKind::Style(style) => {
                changes[first][*style as usize] += 1;
                changes[last][*style as usize] -= 1;
            }
            RangeKind::Mention(id) if points[first] == range.start => mention_at[first] = Some(id),
            RangeKind::Mention(_) => {}
        }
    }

    let mut depth = [0i32; TextStyle::ALL.len()];
    (0..count)
        .map(|at| {
            let mut styles = StyleSet::default();
            for style in TextStyle::ALL {
                depth[style as usize] += changes[at][style as usize];
                if depth[style as usize] > 0 {
                    styles = styles.with(style);
                }
            }
            Atom {
                start: points[at],
                end: points[at + 1],
                styles,
                mention: mention_at[at],
            }
        })
        .collect()
}

fn build(text: &Utf16Text<'_>, atoms: &[Atom<'_>], applied: StyleSet) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    let mut rest = atoms;
    while let [atom, others @ ..] = rest {
        let pending = atom.styles.without(applied);
        if pending.is_empty() {
            let covered = text.slice(atom.start, atom.end);
            match (atom.mention, out.last_mut()) {
                (Some(id), _) => out.push(Segment::Mention {
                    mention_id: id.clone(),
                    text: covered.to_owned(),
                }),
                (None, Some(Segment::Text { text })) => text.push_str(covered),
                (None, _) => out.push(Segment::Text {
                    text: covered.to_owned(),
                }),
            }
            rest = others;
            continue;
        }
        // The style that goes on longest is outermost: fewer, larger elements.
        let (mut style, mut run) = (TextStyle::Bold, 0);
        for candidate in TextStyle::ALL.into_iter().filter(|&s| pending.contains(s)) {
            let length = rest
                .iter()
                .take_while(|a| a.styles.contains(candidate))
                .count();
            if length > run {
                (style, run) = (candidate, length);
            }
        }
        let (covered, after) = rest.split_at(run);
        out.push(Segment::Style {
            style,
            children: build(text, covered, applied.with(style)),
        });
        rest = after;
    }
    out
}
