//! Which properties GTK has, what the web's logical ones are called here, and why the rest is left
//! out.

use super::selector::Why;

/// Properties GTK reads under the web's own name.
const SUPPORTED: &str = "animation animation-delay animation-direction animation-duration \
    animation-fill-mode animation-iteration-count animation-name animation-play-state \
    animation-timing-function background background-blend-mode background-clip background-color \
    background-image background-origin background-position background-repeat background-size \
    border border-bottom border-bottom-color \
    border-bottom-style border-bottom-width border-color border-image border-image-repeat \
    border-image-slice border-image-source border-image-width border-left border-left-color \
    border-left-style border-left-width border-right border-right-color \
    border-right-style border-right-width border-spacing border-style border-top border-top-color \
    border-top-style border-top-width border-width \
    caret-color color filter font font-family font-feature-settings font-kerning \
    font-size font-stretch font-style font-variant font-variant-alternates font-variant-caps \
    font-variant-east-asian font-variant-ligatures font-variant-numeric font-variant-position \
    font-variation-settings font-weight letter-spacing margin margin-bottom \
    margin-left margin-right margin-top min-height min-width opacity outline outline-color \
    outline-offset outline-style outline-width padding padding-bottom padding-left padding-right \
    padding-top text-decoration text-decoration-color text-decoration-line text-decoration-style \
    text-transform transform transform-origin transition \
    transition-delay transition-duration transition-property transition-timing-function \
    -gtk-dpi -gtk-icon-filter -gtk-icon-palette -gtk-icon-shadow -gtk-icon-size -gtk-icon-style \
    -gtk-icon-transform -gtk-secondary-caret-color";

/// How one web declaration is written for GTK.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Rewrite {
    Same,
    /// One property under another name.
    Named(String),
    /// The list the other way round.
    Shadows,
    /// Sizes of corners, of a property of this name.
    Corners(String),
    /// The whole value to both.
    Both(String, String),
    /// The first word to the first, the second (or the first again) to the second.
    Pair(String, String),
    /// `gap: row column` is `border-spacing: column row`.
    Gap,
    /// `line-height`, which goes through a property of our own: see [`super::LINE_HEIGHTS`].
    LineHeight,
    /// `row-gap` or `column-gap`: one axis of `border-spacing`.
    Spacing {
        row: bool,
    },
}

/// `block-start` and its like, as the sides of left-to-right text.
fn sides(axis: &str) -> Option<(&'static str, &'static str)> {
    match axis {
        "block" => Some(("top", "bottom")),
        "inline" => Some(("left", "right")),
        _ => None,
    }
}

fn joined(parts: &[&str]) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("-")
}

/// `padding-block`, `margin-inline-start`, `border-block-end-color` and the rest.
fn logical(name: &str) -> Option<Rewrite> {
    let parts: Vec<&str> = name.split('-').collect();
    let (&kind, rest) = parts.split_first()?;
    if !matches!(kind, "padding" | "margin" | "border") {
        return None;
    }
    let (&axis, rest) = rest.split_first()?;
    let (first, second) = sides(axis)?;
    let (edge, rest) = match rest {
        [edge @ ("start" | "end"), rest @ ..] => (Some(*edge), rest),
        rest => (None, rest),
    };
    let suffix = match rest {
        [] => "",
        [part @ ("width" | "style" | "color")] if kind == "border" => part,
        _ => return None,
    };
    let side = |side| joined(&[kind, side, suffix]);
    Some(match edge {
        Some("start") => Rewrite::Named(side(first)),
        Some(_) => Rewrite::Named(side(second)),
        // A border shorthand is one value for both sides; the others may give each its own.
        None if kind == "border" && suffix.is_empty() => Rewrite::Both(side(first), side(second)),
        None => Rewrite::Pair(side(first), side(second)),
    })
}

fn why_not(name: &str) -> Why {
    let is = |prefixes: &[&str]| prefixes.iter().any(|p| name.starts_with(p));
    let why = if is(&["flex", "grid", "align-", "justify-", "place-", "order"]) {
        "GTK has no flex or grid layout"
    } else if is(&[
        "position", "top", "left", "right", "bottom", "inset", "z-index", "float", "clear",
    ]) {
        "GTK places widgets itself, so position and offsets have no effect"
    } else if is(&[
        "width",
        "height",
        "max-",
        "inline-size",
        "block-size",
        "box-sizing",
        "aspect-ratio",
    ]) {
        "GTK sizes a widget from what is in it; only min-width and min-height can be set"
    } else if is(&["display", "visibility"]) {
        "GTK cannot hide a widget or change its layout from CSS"
    } else if is(&["content"]) {
        "CSS cannot add content in GTK"
    } else if is(&["overflow", "scroll"]) {
        "GTK does not take scrolling from CSS"
    } else if is(&[
        "white-space",
        "text-overflow",
        "text-align",
        "text-indent",
        "vertical-align",
        "word-",
        "line-clamp",
        "hyphens",
    ]) {
        "GTK sets how text wraps and lines up on the widget, not in CSS"
    } else if is(&["cursor", "pointer-events", "user-select"]) {
        "GTK sets this on the widget, not in CSS"
    } else if is(&["-webkit-", "-moz-", "-ms-"]) {
        "only web browsers have this"
    } else {
        return format!("GTK has no \"{name}\" property");
    };
    why.to_owned()
}

/// How `name` (lower-case) is written for GTK, or why it is not.
/// What GTK calls a property that rounds corners.
fn corner(name: &str) -> Option<&str> {
    match name {
        "border-start-start-radius" => Some("border-top-left-radius"),
        "border-start-end-radius" => Some("border-top-right-radius"),
        "border-end-start-radius" => Some("border-bottom-left-radius"),
        "border-end-end-radius" => Some("border-bottom-right-radius"),
        "border-radius"
        | "border-top-left-radius"
        | "border-top-right-radius"
        | "border-bottom-left-radius"
        | "border-bottom-right-radius" => Some(name),
        _ => None,
    }
}

pub(super) fn rewrite(name: &str) -> Result<Rewrite, Why> {
    if matches!(name, "box-shadow" | "text-shadow") {
        return Ok(Rewrite::Shadows);
    }
    if let Some(corner) = corner(name) {
        return Ok(Rewrite::Corners(corner.to_owned()));
    }
    if SUPPORTED.split_ascii_whitespace().any(|p| p == name) {
        return Ok(Rewrite::Same);
    }
    Ok(match name {
        "gap" | "grid-gap" => Rewrite::Gap,
        "line-height" => Rewrite::LineHeight,
        "row-gap" => Rewrite::Spacing { row: true },
        "column-gap" => Rewrite::Spacing { row: false },
        "min-inline-size" => Rewrite::Named("min-width".to_owned()),
        "min-block-size" => Rewrite::Named("min-height".to_owned()),
        _ => logical(name).ok_or_else(|| why_not(name))?,
    })
}
