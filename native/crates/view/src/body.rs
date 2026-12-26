//! The text of a message as pieces to draw one after the other, each in one look.

use std::fmt;

use snowdrop_core::stores::custom_emoji;
use snowdrop_domain::links::{self, Link};
use snowdrop_domain::message::MENTION_PLACEHOLDER;
use snowdrop_domain::reaction_emoji::is_shown_as_emoji;
use snowdrop_domain::segments::{Segment, segments};
use snowdrop_domain::text::{graphemes, is_space, trim, utf16_len};
use snowdrop_domain::{BodyRange, ContactId, TextStyle};

/// With more links than this a message shows none, and likewise for pictures: thousands of them
/// take seconds to lay out.
const MOST_LINKS: usize = 1000;
const MOST_PICTURES: usize = 1000;
/// The shortest of each, in UTF-16 units: `a.co` and `:a:`.
const SHORTEST_LINK: usize = 4;
const SHORTEST_PICTURE: usize = 3;

/// So many emoji and nothing else are shown large.
const MOST_JUMBO: usize = 10;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Body {
    pub pieces: Vec<Piece>,
    /// Only a few emoji, to be shown large.
    pub jumbo: bool,
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Body").finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub look: Look,
    pub kind: Kind,
}

impl fmt::Debug for Piece {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Piece")
            .field("look", &self.look)
            .finish_non_exhaustive()
    }
}

/// Quiet about what was written, as all that is personal.
#[derive(Clone, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// A web address, and where it leads.
    Link(String),
    Mention(ContactId),
    /// The picture of a custom emoji, by its name; the text is what was typed.
    Emoji(String),
}

impl fmt::Debug for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Text => "Text",
            Self::Link(_) => "Link",
            Self::Mention(_) => "Mention",
            Self::Emoji(_) => "Emoji",
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "each can be with each other")]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: Code,
    /// Which of the hidden parts it is in; each is uncovered as a whole.
    pub spoiler: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Code {
    #[default]
    No,
    Inline,
    /// Of several lines: a block of its own.
    Block,
}

/// What the text of a message is drawn with.
pub struct Drawing<'a> {
    pub name_of: &'a dyn Fn(&ContactId) -> String,
    /// Whether there is a picture of the custom emoji of this name.
    pub has_emoji: &'a dyn Fn(&str) -> bool,
    /// Addresses can be followed; not those of someone who was not accepted yet.
    pub links: bool,
}

impl fmt::Debug for Drawing<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Drawing").finish_non_exhaustive()
    }
}

impl Body {
    pub fn new(body: &str, ranges: &[BodyRange], drawing: &Drawing<'_>) -> Self {
        let long_enough = |most: usize, shortest: usize| utf16_len(body) > most * shortest;
        let pictures = || {
            let names = custom_emoji::tokens(body).map(|(_, name)| name);
            names.filter(|name| (drawing.has_emoji)(name))
        };
        let too_many_links =
            long_enough(MOST_LINKS, SHORTEST_LINK) && links::find(body).len() > MOST_LINKS;
        let too_many_pictures =
            long_enough(MOST_PICTURES, SHORTEST_PICTURE) && pictures().nth(MOST_PICTURES).is_some();
        let mut writer = Writer {
            name_of: drawing.name_of,
            has_emoji: if too_many_pictures {
                &|_| false
            } else {
                drawing.has_emoji
            },
            links: drawing.links && !too_many_links,
            pieces: Vec::new(),
            spoilers: 0,
        };
        writer.segments(&segments(body, ranges), Look::default(), Edges::default());
        Self {
            pieces: writer.pieces,
            jumbo: ranges.is_empty() && is_jumbo(body, drawing.has_emoji),
        }
    }
}

fn is_jumbo(body: &str, has_emoji: &dyn Fn(&str) -> bool) -> bool {
    let mut emoji = 0;
    let mut is_emoji = |text: &str| {
        graphemes(text).all(|grapheme| {
            let is_blank = trim(grapheme).is_empty();
            emoji += usize::from(!is_blank);
            is_blank || (emoji <= MOST_JUMBO && is_shown_as_emoji(grapheme))
        })
    };
    let mut from = 0;
    let mut pictures = 0;
    for (at, name) in custom_emoji::tokens(body) {
        if has_emoji(name) {
            if !is_emoji(&body[from..at.start]) {
                return false;
            }
            pictures += 1;
            from = at.end;
        }
    }
    is_emoji(&body[from..]) && (1..=MOST_JUMBO).contains(&(emoji + pictures))
}

/// Whether text runs on into what is before and after it, with no space between.
#[derive(Clone, Copy, Default)]
struct Edges {
    before: bool,
    after: bool,
}

struct Writer<'a> {
    name_of: &'a dyn Fn(&ContactId) -> String,
    has_emoji: &'a dyn Fn(&str) -> bool,
    links: bool,
    pieces: Vec<Piece>,
    spoilers: usize,
}

impl Writer<'_> {
    fn segments(&mut self, segments: &[Segment], look: Look, outer: Edges) {
        for (at, segment) in segments.iter().enumerate() {
            let before = at.checked_sub(1).map(|at| &segments[at]);
            let edges = Edges {
                before: before.map_or(outer.before, |s| !is_space_or_none(last_char(s))),
                after: segments
                    .get(at + 1)
                    .map_or(outer.after, |s| !is_space_or_none(first_char(s))),
            };
            match segment {
                Segment::Text { text } => {
                    // A placeholder that mentions nobody means nothing.
                    let text = text.replace(MENTION_PLACEHOLDER, "");
                    if look.code == Code::No {
                        self.text(&text, look, edges);
                    } else {
                        self.push(&text, look, Kind::Text);
                    }
                }
                Segment::Mention { mention_id, .. } => {
                    let kind = if look.code == Code::No {
                        Kind::Mention(mention_id.clone())
                    } else {
                        Kind::Text
                    };
                    self.push(&format!("@{}", (self.name_of)(mention_id)), look, kind);
                }
                Segment::Style { style, children } => self.style(*style, children, look, edges),
            }
        }
    }

    fn style(&mut self, style: TextStyle, children: &[Segment], mut look: Look, edges: Edges) {
        match style {
            TextStyle::Bold => look.bold = true,
            TextStyle::Italic => look.italic = true,
            TextStyle::Strikethrough => look.strike = true,
            TextStyle::Spoiler => {
                look.spoiler = Some(self.spoilers);
                self.spoilers += 1;
            }
            TextStyle::Monospace if look.code != Code::No => {}
            TextStyle::Monospace if has_line_break(children) => {
                look.code = Code::Block;
                let mut lines = children.to_vec();
                trim_line_breaks(&mut lines, Edge::Start);
                trim_line_breaks(&mut lines, Edge::End);
                return self.segments(&lines, look, edges);
            }
            TextStyle::Monospace => look.code = Code::Inline,
        }
        self.segments(children, look, edges);
    }

    /// Text with the pictures of custom emoji in it.
    fn text(&mut self, text: &str, look: Look, edges: Edges) {
        let mut from = 0;
        for (at, name) in custom_emoji::tokens(text) {
            if !(self.has_emoji)(name) {
                continue;
            }
            let before = Edges {
                before: from > 0 || edges.before,
                after: true,
            };
            self.linked(&text[from..at.start], look, before);
            from = at.end;
            self.push(&text[at], look, Kind::Emoji(name.to_owned()));
        }
        let rest = Edges {
            before: from > 0 || edges.before,
            after: edges.after,
        };
        self.linked(&text[from..], look, rest);
    }

    fn linked(&mut self, text: &str, look: Look, edges: Edges) {
        let mut from = 0;
        let found = if self.links {
            links::find(text)
        } else {
            Vec::new()
        };
        for Link { at, href } in found {
            // A bare domain that runs on into something else is only a part of a word there.
            let is_cut = (edges.before && at.start == 0) || (edges.after && at.end == text.len());
            if is_cut && has_no_scheme(&text[at.clone()]) {
                continue;
            }
            self.push(&text[from..at.start], look, Kind::Text);
            from = at.end;
            self.push(&text[at], look, Kind::Link(href));
        }
        self.push(&text[from..], look, Kind::Text);
    }

    fn push(&mut self, text: &str, look: Look, kind: Kind) {
        if text.is_empty() {
            return;
        }
        if let Some(last) = self.pieces.last_mut()
            && kind == Kind::Text
            && last.kind == Kind::Text
            && last.look == look
        {
            last.text.push_str(text);
            return;
        }
        self.pieces.push(Piece {
            text: text.to_owned(),
            look,
            kind,
        });
    }
}

fn has_no_scheme(address: &str) -> bool {
    let has = |scheme: &str| {
        let start = address.get(..scheme.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    !has("http://") && !has("https://")
}

fn is_space_or_none(c: Option<char>) -> bool {
    c.is_none_or(is_space)
}

/// The characters at the ends of a segment as it is drawn: a mention starts with an `@`.
fn first_char(segment: &Segment) -> Option<char> {
    match segment {
        Segment::Mention { .. } => Some('@'),
        Segment::Text { text } => text.chars().next(),
        Segment::Style { children, .. } => children.iter().find_map(typed_first),
    }
}

fn last_char(segment: &Segment) -> Option<char> {
    match segment {
        Segment::Mention { .. } => Some('@'),
        Segment::Text { text } => text.chars().next_back(),
        Segment::Style { children, .. } => children.iter().rev().find_map(typed_last),
    }
}

fn typed_first(segment: &Segment) -> Option<char> {
    match segment {
        Segment::Mention { text, .. } | Segment::Text { text } => text.chars().next(),
        Segment::Style { children, .. } => children.iter().find_map(typed_first),
    }
}

fn typed_last(segment: &Segment) -> Option<char> {
    match segment {
        Segment::Mention { text, .. } | Segment::Text { text } => text.chars().next_back(),
        Segment::Style { children, .. } => children.iter().rev().find_map(typed_last),
    }
}

fn has_line_break(segments: &[Segment]) -> bool {
    segments.iter().any(|segment| match segment {
        Segment::Mention { text, .. } | Segment::Text { text } => text.contains('\n'),
        Segment::Style { children, .. } => has_line_break(children),
    })
}

#[derive(Clone, Copy)]
enum Edge {
    Start,
    End,
}

/// Takes the line breaks off one end, and whatever is left empty by that.
fn trim_line_breaks(segments: &mut Vec<Segment>, edge: Edge) {
    loop {
        let at = match edge {
            Edge::Start => 0,
            Edge::End => segments.len().saturating_sub(1),
        };
        let is_empty = match segments.get_mut(at) {
            None | Some(Segment::Mention { .. }) => return,
            Some(Segment::Text { text }) => {
                *text = match edge {
                    Edge::Start => text.trim_start_matches('\n'),
                    Edge::End => text.trim_end_matches('\n'),
                }
                .to_owned();
                text.is_empty()
            }
            Some(Segment::Style { children, .. }) => {
                trim_line_breaks(children, edge);
                children.is_empty()
            }
        };
        if !is_empty {
            return;
        }
        segments.remove(at);
    }
}
