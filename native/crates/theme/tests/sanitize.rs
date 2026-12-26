//! The remote-reference guard removes what the TypeScript removes, and more where that one leaks.

mod common;

use common::{cases, replay};
use serde::Deserialize;
use snowdrop_theme::sanitize::{css_unescape, removed_summary, sanitize_user_css};

#[derive(Debug, PartialEq, Deserialize)]
struct Answer {
    css: String,
    removed: Vec<String>,
    summary: Option<String>,
    unescaped: String,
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

/// A carriage return or form feed ends a string for a CSS reader, but not for the TypeScript, which
/// takes the address after it for text and keeps it.
#[test]
fn an_address_after_a_broken_string_is_removed_although_the_typescript_keeps_it() {
    for case in cases::<String, String>("sanitize_newlines") {
        assert!(
            case.output.contains("evil.example"),
            "no longer a leak: {:?}",
            case.input
        );
        let out = sanitize_user_css(&case.input);
        assert!(!out.css.contains("evil.example"), "{:?}", out.css);
        assert!(!out.removed.is_empty(), "{:?}", case.input);
    }
}

/// The TypeScript never returns from these.
#[test]
fn a_lone_backslash_at_the_end_is_kept_as_written() {
    for css in ["\\", "a\\", "a{color:red}\\", "a{}\\\\\\"] {
        let out = sanitize_user_css(css);
        assert_eq!((out.css.as_str(), out.removed.len()), (css, 0));
    }
}

#[test]
fn deep_nesting_is_no_trouble() {
    let css = "a{".repeat(20_000) + &"(".repeat(20_000) + "url(https://evil.example/x)";
    assert!(!sanitize_user_css(&css).css.contains("evil"));
}
