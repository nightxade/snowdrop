//! What a theme token may be set to. Theme files are untrusted, so each kind of token has an
//! allowlist, and nothing may hold an escape, a resource or an at-rule, or end its declaration.
//!
//! These are the patterns the web app falls back on where the engine cannot be asked
//! (`CSS.supports`); there is no engine to ask here.

use std::sync::LazyLock;

use regex::Regex;

use crate::js;
use crate::tokens::Token;

/// The longest value, in UTF-16 units.
const MAX_VALUE: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Color,
    Length,
    Number,
    FontFamily,
    Shadow,
    Easing,
    Duration,
}

pub fn token_kind(token: Token) -> TokenKind {
    let name = token.name();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| name.starts_with(p));
    let ends = ["-width", "-height", "-size", "-radius"]
        .iter()
        .any(|s| name.ends_with(s));
    if ends
        || starts(&[
            "space-",
            "radius-",
            "font-size-",
            "tracking-",
            "tui-gap",
            "tui-pad-",
            "tui-row",
        ])
    {
        TokenKind::Length
    } else if starts(&[
        "font-scale",
        "tui-type-scale",
        "saturation",
        "zoom",
        "line-height-",
        "font-weight-",
    ]) {
        TokenKind::Number
    } else if starts(&["font-"]) {
        TokenKind::FontFamily
    } else if starts(&["shadow-"]) {
        TokenKind::Shadow
    } else if name == "ease" {
        TokenKind::Easing
    } else if starts(&["duration-"]) {
        TokenKind::Duration
    } else {
        TokenKind::Color
    }
}

/// JavaScript's `\s`, inside a character class.
const SPACE: &str =
    r"\t-\r \x{a0}\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}\x{202f}\x{205f}\x{3000}\x{feff}";
const WORD: &str = "0-9A-Za-z_";
const NUMBER: &str = r"-?(?:[0-9]+\.?[0-9]*|\.[0-9]+)";

struct Patterns {
    forbidden: Regex,
    color: Regex,
    length: Regex,
    number: Regex,
    font_family: Regex,
    shadow: Regex,
    easing: Regex,
    duration: Regex,
}

#[allow(
    clippy::expect_used,
    reason = "constant patterns, compiled by every test"
)]
fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("a constant pattern")
}

static PATTERNS: LazyLock<Patterns> = LazyLock::new(|| {
    let function =
        r"(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color-mix|color)\([^()]*(?:\([^()]*\)[^()]*)*\)";
    Patterns {
        forbidden: pattern(
            r"(?i)[\\;{}<>@]|/\*|\*/|url\(|src\(|image-set\(|image\(|cross-fade\(|element\(",
        ),
        color: pattern(&format!(
            r"(?i)^(?:#[0-9a-f]{{3,8}}|[a-z]+|{function}|var\(--snowdrop-[a-z0-9-]+\))$"
        )),
        length: pattern(&format!(
            r"(?i)^(?:0|{NUMBER}(?:px|rem|em|%|vh|vw|ch)|calc\([^;{{}}]*\))$"
        )),
        number: pattern(&format!("^{NUMBER}$")),
        font_family: pattern(&format!(r#"^[{WORD}{SPACE}"',.\-]+$"#)),
        shadow: pattern(&format!(r"^[{WORD}{SPACE}#().,%\-]+$")),
        easing: pattern(&format!(
            r"^(?:ease(?:-in|-out|-in-out)?|linear|cubic-bezier\([0-9{SPACE}.,\-]+\)|steps\([{WORD}{SPACE},]+\))$"
        )),
        duration: pattern(&format!("^{NUMBER}m?s$")),
    }
});

/// Whether `value` is acceptable for `token`.
pub fn is_valid_token_value(token: Token, value: &str) -> bool {
    let v = js::trim(value);
    let patterns = &*PATTERNS;
    if v.is_empty() || js::length(v) > MAX_VALUE || patterns.forbidden.is_match(v) {
        return false;
    }
    let allowed = match token_kind(token) {
        TokenKind::Color => &patterns.color,
        TokenKind::Length => &patterns.length,
        TokenKind::Number => &patterns.number,
        TokenKind::FontFamily => &patterns.font_family,
        TokenKind::Shadow => &patterns.shadow,
        TokenKind::Easing => &patterns.easing,
        TokenKind::Duration => &patterns.duration,
    };
    allowed.is_match(v)
}
