//! The remote-reference guard removes what the TypeScript removes.

mod common;

use common::replay;
use serde::Deserialize;
use snowdrop_theme::sanitize::{css_unescape, removed_summary, sanitize_user_css};

#[derive(Debug, PartialEq, Deserialize)]
struct Answer {
    css: String,
    removed: Vec<String>,
    summary: Option<String>,
    unescaped: String,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Cleaned {
    css: String,
    removed: Vec<String>,
}

#[test]
fn custom_css_is_cleaned_the_same() {
    replay("sanitize", |css: &String| {
        let out = sanitize_user_css(css);
        Answer {
            summary: removed_summary(out.removed.len()),
            css: out.css,
            removed: out.removed,
            unescaped: css_unescape(css),
        }
    });
}

/// Strings that a newline of any kind ends, and a backslash with nothing after it.
#[test]
fn broken_css_is_cleaned_the_same() {
    replay("sanitize_broken", |css: &String| {
        let out = sanitize_user_css(css);
        assert!(!out.css.contains("evil.example"), "{:?}", out.css);
        Cleaned {
            css: out.css,
            removed: out.removed,
        }
    });
}

#[test]
fn deep_nesting_is_no_trouble() {
    let css = "a{".repeat(20_000) + &"(".repeat(20_000) + "url(https://evil.example/x)";
    assert!(!sanitize_user_css(&css).css.contains("evil"));
}
