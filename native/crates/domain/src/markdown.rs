//! Markdown to Signal's body ranges, so the official apps show real formatting.
//!
//! ```text
//! **bold**  *italic*  _italic_  ***both***  ~~strike~~  ||spoiler||
//! `code`  ``code with ` inside``  ```lang\nfenced code```
//! \*  (a backslash escapes any of  \ * _ ~ | ` )
//! ```
//!
//! This is `CommonMark`'s delimiter-run procedure, linear in the input. It differs on purpose, for
//! chat: `__x__` is not bold, so `__init__.py` survives; `~~` and `||` are exactly two characters;
//! `*`, `~~` and `||` work inside a word while `_` does not; and an http(s) address is left alone.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::message::{BodyRange, MAX_BODY_RANGES, RangeKind, TextStyle};
use crate::text::{is_punctuation, is_space, is_word_char, utf16_len};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedMarkdown {
    pub body: String,
    pub ranges: Vec<BodyRange>,
}

const ESCAPABLE: [char; 6] = ['\\', '*', '_', '~', '|', '`'];

/// The longest address looked at, in UTF-16 units.
const MAX_URL_UNITS: usize = 2048;

/// Tags dropped from the first line of a fenced block. Any other word there is content.
const CODE_LANGUAGES: &str = "js javascript ts typescript jsx tsx json json5 py python rb ruby rs rust go java kt \
    kotlin c h cpp c++ cc hpp cs csharp fs fsharp swift dart lua r php pl perl sh bash zsh fish shell console ps \
    powershell sql html xml svg css scss sass less yaml yml toml ini md markdown diff patch text txt plaintext \
    dockerfile makefile graphql gql proto elixir ex erlang hs haskell scala clj clojure ocaml ml nix vim zig asm \
    wasm tex latex csv log";

/// Turns what was typed into a plain body and its ranges.
pub fn parse(text: &str) -> ParsedMarkdown {
    let mut tokens = tokenize(text);
    let spans = match_emphasis(&mut tokens);
    assemble(&mut tokens, &spans)
}

/// Escapes text so that [`parse`] gives it back unchanged.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if ESCAPABLE.contains(&c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Marker {
    Star,
    Underscore,
    Tilde,
    Bar,
}

impl Marker {
    fn of(c: char) -> Option<Self> {
        match c {
            '*' => Some(Self::Star),
            '_' => Some(Self::Underscore),
            '~' => Some(Self::Tilde),
            '|' => Some(Self::Bar),
            _ => None,
        }
    }

    fn char(self) -> char {
        match self {
            Self::Star => '*',
            Self::Underscore => '_',
            Self::Tilde => '~',
            Self::Bar => '|',
        }
    }

    /// Only ever used two at a time.
    fn is_paired(self) -> bool {
        matches!(self, Self::Tilde | Self::Bar)
    }

    fn accepts(self, run: usize) -> bool {
        match self {
            Self::Star => true,
            Self::Underscore => run == 1,
            Self::Tilde | Self::Bar => run == 2,
        }
    }

    fn style(self, used: usize) -> TextStyle {
        match self {
            Self::Tilde => TextStyle::Strikethrough,
            Self::Bar => TextStyle::Spoiler,
            _ if used == 2 => TextStyle::Bold,
            _ => TextStyle::Italic,
        }
    }
}

#[derive(Debug)]
struct Delimiter {
    marker: Marker,
    length: usize,
    can_open: bool,
    can_close: bool,
    /// Characters used up from the left (as a closer) and from the right (as an opener).
    used_left: usize,
    used_right: usize,
    /// Where it ended up in the body.
    close_at: usize,
    open_at: usize,
}

#[derive(Debug)]
enum Token {
    Text(String),
    Code(String),
    Delimiter(Delimiter),
}

#[derive(Debug)]
struct Span {
    opener: usize,
    closer: usize,
    style: TextStyle,
}

// Tokens

struct Tokenizer<'a> {
    src: &'a str,
    /// Where each run of backticks starts, by its length.
    backticks: HashMap<usize, Vec<usize>>,
    tokens: Vec<Token>,
    text: String,
}

fn tokenize(src: &str) -> Vec<Token> {
    let mut tokenizer = Tokenizer {
        src,
        backticks: index_backticks(src),
        tokens: Vec::new(),
        text: String::new(),
    };
    let mut at = 0;
    while let Some(c) = src[at..].chars().next() {
        at = tokenizer.step(at, c);
    }
    tokenizer.flush();
    tokenizer.tokens
}

impl Tokenizer<'_> {
    /// Reads one thing at `at`, which starts with `c`, and says where the next one is.
    fn step(&mut self, at: usize, c: char) -> usize {
        let rest = &self.src[at..];
        if c == '\\'
            && let Some(escaped) = rest[1..].chars().next().filter(|c| ESCAPABLE.contains(c))
        {
            self.text.push(escaped);
            return at + 1 + escaped.len_utf8();
        }
        if c == '`' {
            return self.code(at);
        }
        let before = self.src[..at].chars().next_back();
        if matches!(c, 'h' | 'H')
            && !before.is_some_and(is_word_char)
            && let Some(url) = url_at(rest)
        {
            self.text.push_str(url);
            return at + url.len();
        }
        if let Some(marker) = Marker::of(c) {
            let length = run_length(rest, c);
            let end = at + length;
            if marker.accepts(length) {
                let after = self.src[end..].chars().next();
                let (can_open, can_close) = flanking(marker, before, after);
                self.flush();
                self.tokens.push(Token::Delimiter(Delimiter {
                    marker,
                    length,
                    can_open,
                    can_close,
                    used_left: 0,
                    used_right: 0,
                    close_at: 0,
                    open_at: 0,
                }));
            } else {
                self.text.push_str(&self.src[at..end]);
            }
            return end;
        }
        self.text.push(c);
        at + c.len_utf8()
    }

    /// A code span, or the backticks themselves if nothing closes them or nothing is inside.
    fn code(&mut self, at: usize) -> usize {
        let length = run_length(&self.src[at..], '`');
        let inside = at + length;
        let runs = self.backticks.get(&length).map_or(&[][..], Vec::as_slice);
        let Some(&close) = runs.get(runs.partition_point(|&run| run < inside)) else {
            self.text.push_str(&self.src[at..inside]);
            return inside;
        };
        let raw = &self.src[inside..close];
        let content = if length >= 3 {
            fenced(raw)
        } else {
            inline(raw)
        };
        let end = close + length;
        if content.is_empty() {
            self.text.push_str(&self.src[at..end]);
        } else {
            self.flush();
            self.tokens.push(Token::Code(content.to_owned()));
        }
        end
    }

    fn flush(&mut self) {
        if !self.text.is_empty() {
            self.tokens
                .push(Token::Text(std::mem::take(&mut self.text)));
        }
    }
}

fn run_length(text: &str, c: char) -> usize {
    text.chars().take_while(|&next| next == c).count()
}

fn index_backticks(src: &str) -> HashMap<usize, Vec<usize>> {
    let mut runs: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut at = 0;
    while let Some(found) = src[at..].find('`') {
        let start = at + found;
        let length = run_length(&src[start..], '`');
        runs.entry(length).or_default().push(start);
        at = start + length;
    }
    runs
}

fn fenced(raw: &str) -> &str {
    let content = match raw.split_once('\n') {
        Some((first, rest)) if is_language(first.trim_matches([' ', '\t'])) => rest,
        Some(("", rest)) => rest,
        _ => raw,
    };
    content.strip_suffix('\n').unwrap_or(content)
}

fn is_language(tag: &str) -> bool {
    !tag.is_empty()
        && CODE_LANGUAGES
            .split_ascii_whitespace()
            .any(|language| language.eq_ignore_ascii_case(tag))
}

/// Without one space on each side, so that `` ` `` can be shown.
fn inline(raw: &str) -> &str {
    match raw
        .strip_prefix(' ')
        .and_then(|rest| rest.strip_suffix(' '))
    {
        Some(inner) if !raw.chars().all(is_space) => inner,
        _ => raw,
    }
}

/// The address `text` starts with, without the punctuation that ends a sentence.
pub(crate) fn url_at(text: &str) -> Option<&str> {
    let scheme = ["https://", "http://"].into_iter().find(|scheme| {
        text.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    })?;
    let mut units = 0;
    let end = text
        .char_indices()
        .find(|&(_, c)| {
            units += c.len_utf16();
            // A backslash ends it, so an escape right after it still works.
            units > MAX_URL_UNITS || is_space(c) || matches!(c, '<' | '>' | '"' | '`' | '\\')
        })
        .map_or(text.len(), |(at, _)| at);
    (end > scheme.len()).then(|| {
        text[..end].trim_end_matches([
            '.', ',', '!', '?', ';', ':', '\'', '"', ')', ']', '}', '*', '_', '~', '|',
        ])
    })
}

/// Whether a run can open and close emphasis, from the characters around it.
fn flanking(marker: Marker, before: Option<char>, after: Option<char>) -> (bool, bool) {
    let blank = |c: Option<char>| c.is_none_or(is_space);
    let punctuation = |c: Option<char>| c.is_some_and(is_punctuation);
    if marker != Marker::Underscore {
        return (!blank(after), !blank(before));
    }
    let left = !blank(after) && (!punctuation(after) || blank(before) || punctuation(before));
    let right = !blank(before) && (!punctuation(before) || blank(after) || punctuation(after));
    // Never inside a word.
    (
        left && (!right || punctuation(before)),
        right && (!left || punctuation(after)),
    )
}

// Matching

/// The delimiters still in play: a doubly linked list over a vector.
struct Stack {
    nodes: Vec<Node>,
}

struct Node {
    token: usize,
    marker: Marker,
    /// The run's own length, and how much of it is left.
    length: usize,
    left: usize,
    can_open: bool,
    can_close: bool,
    prev: Option<usize>,
    next: Option<usize>,
}

impl Stack {
    fn new(tokens: &[Token]) -> Self {
        let mut nodes: Vec<Node> = Vec::new();
        for (token, delimiter) in tokens.iter().enumerate() {
            let Token::Delimiter(d) = delimiter else {
                continue;
            };
            if !d.can_open && !d.can_close {
                continue;
            }
            let at = nodes.len();
            if let Some(last) = nodes.last_mut() {
                last.next = Some(at);
            }
            nodes.push(Node {
                token,
                marker: d.marker,
                length: d.length,
                left: d.length,
                can_open: d.can_open,
                can_close: d.can_close,
                prev: at.checked_sub(1),
                next: None,
            });
        }
        Self { nodes }
    }

    fn remove(&mut self, at: usize) {
        let (prev, next) = (self.nodes[at].prev, self.nodes[at].next);
        if let Some(prev) = prev {
            self.nodes[prev].next = next;
        }
        if let Some(next) = next {
            self.nodes[next].prev = prev;
        }
    }

    /// The nearest delimiter before `closer` that it can close, looking no further than `bottom`.
    fn opener_for(&self, closer: usize, bottom: Option<usize>) -> Option<usize> {
        let mut at = self.nodes[closer].prev;
        while at != bottom {
            let candidate = at?;
            if self.matches(candidate, closer) {
                return at;
            }
            at = self.nodes[candidate].prev;
        }
        None
    }

    fn matches(&self, opener: usize, closer: usize) -> bool {
        let (o, c) = (&self.nodes[opener], &self.nodes[closer]);
        if o.marker != c.marker || !o.can_open {
            return false;
        }
        if c.marker.is_paired() {
            return o.left >= 2 && c.left >= 2;
        }
        // CommonMark's rule of 3: keeps `*foo**bar*` from nesting wrongly.
        let ambiguous = o.can_close || c.can_open;
        let multiple_of_3 = (o.length + c.length).is_multiple_of(3)
            && !(o.length.is_multiple_of(3) && c.length.is_multiple_of(3));
        !(ambiguous && multiple_of_3)
    }
}

fn match_emphasis(tokens: &mut [Token]) -> Vec<Span> {
    let mut stack = Stack::new(tokens);
    let mut spans = Vec::new();
    // How far back it is worth looking, per kind of closer. This is what keeps it linear.
    let mut bottoms: HashMap<(Marker, bool, usize), Option<usize>> = HashMap::new();
    let mut current = (!stack.nodes.is_empty()).then_some(0);

    while let Some(closer) = current {
        let node = &stack.nodes[closer];
        if !node.can_close {
            current = node.next;
            continue;
        }
        let key = (node.marker, node.can_open, node.length % 3);
        let bottom = bottoms.get(&key).copied().flatten();
        let Some(opener) = stack.opener_for(closer, bottom) else {
            let (prev, next, can_open) = (node.prev, node.next, node.can_open);
            bottoms.insert(key, prev);
            current = next;
            if !can_open {
                stack.remove(closer);
            }
            continue;
        };

        let used = stack.nodes[opener]
            .left
            .min(stack.nodes[closer].left)
            .min(2);
        spans.push(Span {
            opener: stack.nodes[opener].token,
            closer: stack.nodes[closer].token,
            style: stack.nodes[closer].marker.style(used),
        });
        stack.nodes[opener].left -= used;
        stack.nodes[closer].left -= used;
        if let Token::Delimiter(d) = &mut tokens[stack.nodes[opener].token] {
            d.used_right += used;
        }
        if let Token::Delimiter(d) = &mut tokens[stack.nodes[closer].token] {
            d.used_left += used;
        }
        // What lies between a matched pair can match nothing any more.
        stack.nodes[opener].next = Some(closer);
        stack.nodes[closer].prev = Some(opener);
        if stack.nodes[opener].left == 0 {
            stack.remove(opener);
        }
        if stack.nodes[closer].left == 0 {
            current = stack.nodes[closer].next;
            stack.remove(closer);
        }
    }
    spans
}

// Putting it together

fn assemble(tokens: &mut [Token], spans: &[Span]) -> ParsedMarkdown {
    let mut body = String::new();
    let mut length = 0;
    let mut ranges = Vec::new();
    for token in tokens.iter_mut() {
        match token {
            Token::Text(text) => {
                length += utf16_len(text);
                body.push_str(text);
            }
            Token::Code(text) => {
                let end = length + utf16_len(text);
                ranges.push(StyleRange {
                    start: length,
                    end,
                    style: TextStyle::Monospace,
                });
                length = end;
                body.push_str(text);
            }
            Token::Delimiter(d) => {
                // Whatever nothing used, in the middle, is literal.
                let literal = d.length - d.used_left - d.used_right;
                d.close_at = length;
                body.extend(std::iter::repeat_n(d.marker.char(), literal));
                length += literal;
                d.open_at = length;
            }
        }
    }
    for span in spans {
        if let (Token::Delimiter(opener), Token::Delimiter(closer)) =
            (&tokens[span.opener], &tokens[span.closer])
            && closer.close_at > opener.open_at
        {
            ranges.push(StyleRange {
                start: opener.open_at,
                end: closer.close_at,
                style: span.style,
            });
        }
    }
    ParsedMarkdown {
        body,
        ranges: normalize(&ranges),
    }
}

#[derive(Clone, Copy, Debug)]
struct StyleRange {
    start: usize,
    end: usize,
    style: TextStyle,
}

/// Joins ranges of one style that touch or overlap: nesting a style in itself means nothing to
/// Signal and confuses its apps. Sorted by start, longest first.
fn normalize(ranges: &[StyleRange]) -> Vec<BodyRange> {
    let mut styles: Vec<TextStyle> = Vec::new();
    for range in ranges {
        if !styles.contains(&range.style) {
            styles.push(range.style);
        }
    }
    let mut out: Vec<StyleRange> = Vec::new();
    for style in styles {
        let mut same: Vec<StyleRange> = ranges
            .iter()
            .copied()
            .filter(|range| range.style == style)
            .collect();
        same.sort_by_key(|range| range.start);
        let mut joined: Vec<StyleRange> = Vec::new();
        for range in same {
            match joined.last_mut() {
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => joined.push(range),
            }
        }
        out.extend(joined);
    }
    out.sort_by_key(|range| (range.start, std::cmp::Reverse(range.end)));
    out.truncate(MAX_BODY_RANGES);
    out.into_iter()
        .map(|range| BodyRange {
            start: offset(range.start),
            length: offset(range.end - range.start),
            kind: RangeKind::Style(range.style),
        })
        .collect()
}

fn offset(units: usize) -> i64 {
    i64::try_from(units).unwrap_or(i64::MAX)
}
