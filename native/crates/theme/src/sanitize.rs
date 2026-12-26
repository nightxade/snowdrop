//! Privacy guard for user CSS (Custom CSS, imported themes).
//!
//! Any fetch from a third party is a beacon, and attribute selectors or `unicode-range` can even
//! leak what is on screen. So every statement that names a resource is removed unless all its
//! targets are inline (`data:`, `blob:`), and `@import` is removed whatever it imports. A target
//! that is a `var()` counts as remote.
//!
//! The CSS is tokenised once, and the same tokens split it into statements and judge each one. What
//! survives is emitted as written. Everything is counted in UTF-16 units, as the TypeScript does.

use std::ops::Range;

use crate::js;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sanitized {
    pub css: String,
    /// Normalised snippets of what was removed.
    pub removed: Vec<String>,
}

/// The longest snippet of a removed statement.
const SNIPPET: usize = 120;

fn unit(units: &[u16], at: usize) -> Option<char> {
    units
        .get(at)
        .map(|&u| char::from_u32(u32::from(u)).unwrap_or('\u{fffd}'))
}

fn is_hex(units: &[u16], at: usize) -> bool {
    unit(units, at).is_some_and(|c| c.is_ascii_hexdigit())
}

fn is_space(c: Option<char>) -> bool {
    matches!(c, Some(' ' | '\t' | '\n' | '\r' | '\u{c}'))
}

fn is_newline(c: Option<char>) -> bool {
    matches!(c, Some('\n' | '\r' | '\u{c}'))
}

fn is_ident(u: u16) -> bool {
    u >= 0x80 || u8::try_from(u).is_ok_and(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn unescape(input: &[u16]) -> String {
    let mut out: Vec<u16> = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if unit(input, i) != Some('\\') {
            out.push(input[i]);
            i += 1;
        } else if i + 1 == input.len() {
            break;
        } else if unit(input, i + 1) == Some('\n') {
            i += 2;
        } else if is_hex(input, i + 1) {
            let mut j = i + 1;
            let mut code = 0;
            while j - i - 1 < 6 && is_hex(input, j) {
                code = code * 16 + unit(input, j).and_then(|c| c.to_digit(16)).unwrap_or(0);
                j += 1;
            }
            // One space after a hex escape belongs to it.
            if unit(input, j).is_some_and(js::is_space) {
                j += 1;
            }
            push_code(&mut out, code);
            i = j;
        } else {
            out.push(input[i + 1]);
            i += 2;
        }
    }
    String::from_utf16_lossy(&out)
}

fn push_code(out: &mut Vec<u16>, code: u32) {
    match u16::try_from(code) {
        Ok(0) => out.push(0xfffd),
        // A lone surrogate stays one, so that two escapes can spell one character.
        Ok(unit) => out.push(unit),
        Err(_) => {
            let c = char::from_u32(code).unwrap_or('\u{fffd}');
            out.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        }
    }
}

/// Decodes CSS escapes (`\69`, `\3a `, `\:`, escaped newlines).
pub fn css_unescape(input: &str) -> String {
    unescape(&input.encode_utf16().collect::<Vec<_>>())
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Comment,
    /// A quoted string, decoded.
    String(String),
    /// An unquoted `url(…)`, decoded.
    Url(String),
    /// `name(`, decoded and lower-cased.
    Function(String),
    /// `@name`, decoded and lower-cased.
    At(String),
    Open,
    Close,
    /// `{`, `;` or `}`.
    Punct(End),
    Other,
}

/// What ended a statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// `{`: it was a prelude.
    Prelude,
    Semicolon,
    Brace,
    Input,
}

struct Token {
    kind: Kind,
    span: Range<usize>,
}

/// The end of the escape starting at the backslash at `i`.
fn escape_end(css: &[u16], i: usize) -> usize {
    match unit(css, i + 1) {
        None => i + 1,
        c if is_newline(c) => i + 1,
        Some(c) if !c.is_ascii_hexdigit() => i + 2,
        _ => {
            let mut j = i + 1;
            while j - i - 1 < 6 && is_hex(css, j) {
                j += 1;
            }
            j + usize::from(is_space(unit(css, j)))
        }
    }
}

/// Whether a backslash at `i` starts an escape.
fn escapes(css: &[u16], i: usize) -> bool {
    unit(css, i) == Some('\\') && i + 1 < css.len() && !is_newline(unit(css, i + 1))
}

fn ident_end(css: &[u16], i: usize) -> usize {
    let mut j = i;
    while j < css.len() {
        if escapes(css, j) {
            j = escape_end(css, j);
        } else if is_ident(css[j]) {
            j += 1;
        } else {
            break;
        }
    }
    j
}

fn lowered(css: &[u16]) -> String {
    unescape(css).to_lowercase()
}

/// A quoted string from `start`: its token kind and end.
fn string(css: &[u16], start: usize) -> (Kind, usize) {
    let quote = css[start];
    let mut i = start + 1;
    while i < css.len() && css[i] != quote && !is_newline(unit(css, i)) {
        // A carriage return and line feed pair is one newline, escaped or not.
        let crlf = unit(css, i) == Some('\\')
            && unit(css, i + 1) == Some('\r')
            && unit(css, i + 2) == Some('\n');
        i += if crlf {
            3
        } else if unit(css, i) == Some('\\') {
            2
        } else {
            1
        };
    }
    let text = unescape(&css[start + 1..i.min(css.len())]);
    // The closing quote belongs to the token; a newline does not.
    if css.get(i) == Some(&quote) {
        i += 1;
    }
    (Kind::String(text), i.min(css.len()))
}

/// The unquoted `url(…)` whose value starts at `from`.
fn url(css: &[u16], from: usize) -> (Kind, usize) {
    let mut j = from;
    while j < css.len() && unit(css, j) != Some(')') {
        j += if unit(css, j) == Some('\\') { 2 } else { 1 };
    }
    let value = js::trim(&unescape(&css[from..j.min(css.len())])).to_owned();
    // A quote or `(` inside makes a bad url, which is dropped: never inline.
    let value = if value.contains(['"', '\'', '(']) {
        format!("bad:{value}")
    } else {
        value
    };
    (Kind::Url(value), (j + 1).min(css.len()))
}

/// An identifier or function from `start`.
fn word(css: &[u16], start: usize) -> (Option<Kind>, usize) {
    let end = ident_end(css, start);
    let name = lowered(&css[start..end]);
    if unit(css, end) != Some('(') {
        return (Some(Kind::Other), end);
    }
    if name == "url" {
        let mut k = end + 1;
        while is_space(unit(css, k)) {
            k += 1;
        }
        if !matches!(unit(css, k), Some('"' | '\'')) {
            let (kind, end) = url(css, k);
            return (Some(kind), end);
        }
    }
    (Some(Kind::Function(name)), end + 1)
}

/// The token at `i`, if it is one (space is not), and where the next starts.
fn token(css: &[u16], i: usize) -> (Option<Kind>, usize) {
    let c = unit(css, i);
    let next = unit(css, i + 1);
    match c {
        _ if is_space(c) => (None, i + 1),
        Some('/') if next == Some('*') => {
            let close = css[i + 2..]
                .windows(2)
                .position(|w| w == [u16::from(b'*'), u16::from(b'/')]);
            (
                Some(Kind::Comment),
                close.map_or(css.len(), |at| i + at + 4),
            )
        }
        Some('"' | '\'') => {
            let (kind, end) = string(css, i);
            (Some(kind), end)
        }
        Some('@') if css.get(i + 1).is_some_and(|&u| is_ident(u)) || next == Some('\\') => {
            let end = ident_end(css, i + 1);
            (Some(Kind::At(lowered(&css[i + 1..end]))), end)
        }
        _ if is_ident(css[i]) || escapes(css, i) => word(css, i),
        Some('(') => (Some(Kind::Open), i + 1),
        Some(')') => (Some(Kind::Close), i + 1),
        Some('{') => (Some(Kind::Punct(End::Prelude)), i + 1),
        Some(';') => (Some(Kind::Punct(End::Semicolon)), i + 1),
        Some('}') => (Some(Kind::Punct(End::Brace)), i + 1),
        _ => (Some(Kind::Other), i + 1),
    }
}

fn tokenise(css: &[u16]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < css.len() {
        let (kind, end) = token(css, i);
        if let Some(kind) = kind {
            out.push(Token { kind, span: i..end });
        }
        i = end;
    }
    out
}

fn is_inline(target: &str) -> bool {
    target.starts_with("data:") || target.starts_with("blob:")
}

/// A function's name without a vendor prefix.
fn unprefixed(name: &str) -> &str {
    name.strip_prefix('-')
        .and_then(|rest| rest.split_once('-'))
        .filter(|(vendor, _)| !vendor.is_empty() && vendor.bytes().all(|b| b.is_ascii_lowercase()))
        .map_or(name, |(_, rest)| rest)
}

const RESOURCE_FUNCTIONS: [&str; 6] = ["url", "image-set", "src", "image", "cross-fade", "element"];
/// Functions whose value is not known when the CSS is read.
const UNKNOWN_FUNCTIONS: [&str; 2] = ["var", "attr"];

/// Whether a statement fetches nothing remote.
fn is_safe(tokens: &[Token]) -> bool {
    // For each open parenthesis: is it a resource function's?
    let mut open: Vec<bool> = Vec::new();
    let mut resources = 0usize;
    let mut resource = false;
    let mut targets = 0usize;
    let mut remote = false;
    let mut target = |value: &str| {
        targets += 1;
        remote |= !is_inline(value);
    };
    for token in tokens {
        match &token.kind {
            // Nothing a user's CSS imports can be safe: the imported sheet is never checked.
            Kind::At(name) if name == "import" => return false,
            Kind::Function(name) => {
                let name = unprefixed(name);
                let is_resource = RESOURCE_FUNCTIONS.contains(&name);
                resource |= is_resource;
                if resources > 0 && UNKNOWN_FUNCTIONS.contains(&name) {
                    target("var(");
                }
                resources += usize::from(is_resource);
                open.push(is_resource);
            }
            Kind::Open => open.push(false),
            Kind::Close => resources -= usize::from(open.pop() == Some(true)),
            Kind::Url(value) => {
                resource = true;
                target(&value.to_lowercase());
            }
            // Any string inside a resource function is a target.
            Kind::String(value) if resources > 0 => target(&js::trim(value).to_lowercase()),
            _ => {}
        }
    }
    !resource || (targets > 0 && !remote)
}

struct Statement<'a> {
    span: Range<usize>,
    tokens: &'a [Token],
    end: End,
}

/// Splits at `{`, `;` and `}` outside strings, comments and parentheses.
fn statements(length: usize, tokens: &[Token]) -> Vec<Statement<'_>> {
    let mut out = Vec::new();
    let (mut start, mut from) = (0, 0);
    // `url(data:image/png;base64,…)` holds a `;` that ends nothing.
    let mut parens = 0usize;
    for (at, token) in tokens.iter().enumerate() {
        match token.kind {
            Kind::Open | Kind::Function(_) => parens += 1,
            Kind::Close => parens = parens.saturating_sub(1),
            Kind::Punct(end) if !(end == End::Semicolon && parens > 0) => {
                parens = 0;
                out.push(Statement {
                    span: start..token.span.end,
                    tokens: &tokens[from..=at],
                    end,
                });
                (start, from) = (token.span.end, at + 1);
            }
            _ => {}
        }
    }
    if start < length {
        out.push(Statement {
            span: start..length,
            tokens: &tokens[from..],
            end: End::Input,
        });
    }
    out
}

/// The statement without comments, decoded, lower-cased and on one line.
fn snippet(css: &[u16], statement: &Statement<'_>) -> String {
    let mut plain = Vec::new();
    let mut at = statement.span.start;
    for token in statement.tokens {
        if token.kind == Kind::Comment {
            plain.extend_from_slice(&css[at..token.span.start]);
            at = token.span.end;
        }
    }
    plain.extend_from_slice(&css[at..statement.span.end]);
    let text = lowered(&plain);
    let line = text
        .split(js::is_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let units: Vec<u16> = line.encode_utf16().take(SNIPPET).collect();
    String::from_utf16_lossy(&units)
}

pub fn sanitize_user_css(input: &str) -> Sanitized {
    let css: Vec<u16> = input.encode_utf16().collect();
    let tokens = tokenise(&css);
    let mut removed = Vec::new();
    let mut kept: Vec<u16> = Vec::with_capacity(css.len());
    // How deep inside a removed block (its prelude named a resource).
    let mut skipping = 0usize;
    for statement in statements(css.len(), &tokens) {
        if skipping > 0 {
            match statement.end {
                End::Prelude => skipping += 1,
                End::Brace => skipping -= 1,
                End::Semicolon | End::Input => {}
            }
        } else if is_safe(statement.tokens) {
            kept.extend_from_slice(&css[statement.span.clone()]);
        } else {
            removed.push(snippet(&css, &statement));
            match statement.end {
                End::Prelude => skipping = 1,
                // A closing brace stays, so that the block around it stays balanced.
                End::Brace => kept.push(u16::from(b'}')),
                End::Semicolon | End::Input => {}
            }
        }
    }
    Sanitized {
        css: String::from_utf16_lossy(&kept),
        removed,
    }
}

/// What the interface says about it, or nothing when nothing was removed.
pub fn removed_summary(count: usize) -> Option<String> {
    let s = if count == 1 { "" } else { "s" };
    (count > 0).then(|| format!("Removed {count} remote reference{s}"))
}
