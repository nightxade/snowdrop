//! What the page about the look has to work out.

use snowdrop_domain::ids::Millis;
use snowdrop_theme::Theme;
use snowdrop_theme::ThemeKind;
use snowdrop_theme::color::contrast_ratio;
use snowdrop_theme::engine::{accent_context, derive_accent_tokens};
use snowdrop_theme::tokens::Token;

/// What text has to stand out from what is behind it, and what anything else has to.
const FOR_TEXT: f64 = 4.5;
const FOR_SHAPES: f64 = 3.0;

/// Why the user's accent is hard to see on this theme, if it is.
pub fn accent_warning(theme: &Theme, accent: Option<&str>) -> Option<String> {
    let accent = accent.filter(|accent| !accent.is_empty())?;
    let tokens = derive_accent_tokens(accent, theme.kind);
    let of_text = tokens
        .get(Token::TextOnAccent)
        .map_or(f64::INFINITY, |on| contrast_ratio(accent, on));
    let around = accent_context(theme, Some(accent));
    let of_shapes = contrast_ratio(&around.accent, &around.background);
    let text = (of_text < FOR_TEXT).then(|| {
        format!("Text on this colour has a contrast of {of_text:.1}:1 (readable text needs 4.5:1).")
    });
    let shapes = (of_shapes < FOR_SHAPES).then(|| {
        format!(
            "It stands out only {of_shapes:.1}:1 from the {} background (buttons and rings need \
             3:1).",
            theme.name
        )
    });
    if text.is_none() && shapes.is_none() {
        return None;
    }
    let advice = "Pick a deeper or brighter shade. Accent-coloured text is adjusted automatically \
                  to stay readable.";
    let says: Vec<_> = text.into_iter().chain(shapes).collect();
    Some(format!("{} {advice}", says.join(" ")))
}

pub const fn kind_name(kind: ThemeKind) -> &'static str {
    match kind {
        ThemeKind::Light => "Light",
        ThemeKind::Dark => "Dark",
    }
}

/// `#rrggbb` out of what was typed as a colour, once it is one.
pub fn typed_colour(text: &str) -> Option<String> {
    let hex = text.strip_prefix('#').unwrap_or(text);
    let is_hex = hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit());
    is_hex.then(|| format!("#{}", hex.to_ascii_lowercase()))
}

/// A message to see the look on.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub name: &'static str,
    /// The colour of its picture, out of the palette.
    pub hue: u8,
    pub text: &'static str,
    /// How long ago it came.
    pub ago: Millis,
}

pub const SAMPLES: [Sample; 2] = [
    Sample {
        name: "Mira Okafor",
        hue: 7,
        text: "Rope’s in the car. Leaving at 6 if anyone wants a lift.",
        ago: 9 * 60_000,
    },
    Sample {
        name: "Theo Lind",
        hue: 1,
        text: "Count me in, I’ll bring the chalk.",
        ago: 3 * 60_000,
    },
];
