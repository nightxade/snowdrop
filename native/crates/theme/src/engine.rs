//! What the settings of the Appearance page turn into: the theme's sheet, the plugin and Custom CSS
//! after it, and the attributes of the window.

use crate::builtin::{Theme, ThemeKind, find_theme};
use crate::color::{adjust_lightness, composite_over, contrast_ratio, parse_hex, with_alpha};
use crate::js;
use crate::sanitize::sanitize_user_css;
use crate::tokens::{Token, TokenMap};
use crate::zoom::effective_zoom;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shell {
    #[default]
    Standard,
    Tui,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReducedMotion {
    /// As the desktop is set.
    #[default]
    System,
    On,
    Off,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Appearance {
    pub theme_id: String,
    /// The accent colour chosen over the theme's.
    pub accent: Option<String>,
    pub shell: Shell,
    /// The message text size in px, 12 to 24.
    pub font_size: f64,
    /// The number the user sees: 1 is "100%".
    pub zoom: f64,
    pub saturation: f64,
    pub reduced_motion: ReducedMotion,
    pub custom_css: String,
    pub plugin_css: String,
    /// Imported themes and plugins' themes.
    pub extra_themes: Vec<Theme>,
    pub strong_focus: bool,
    pub large_targets: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme_id: crate::DEFAULT_THEME_ID.to_owned(),
            accent: None,
            shell: Shell::Standard,
            font_size: 15.0,
            zoom: 1.0,
            saturation: 1.0,
            reduced_motion: ReducedMotion::System,
            custom_css: String::new(),
            plugin_css: String::new(),
            extra_themes: Vec::new(),
            strong_focus: false,
            large_targets: false,
        }
    }
}

const ON_DARK: &str = "#08130e";
const ON_LIGHT: &str = "#ffffff";

/// The accent family from one colour. Hover moves away from the background, active the other way,
/// and text on the accent is whichever of near-black and white reads better.
pub fn derive_accent_tokens(accent: &str, kind: ThemeKind) -> TokenMap {
    if parse_hex(accent).is_none() {
        return TokenMap::new();
    }
    let sign = match kind {
        ThemeKind::Dark => 1.0,
        ThemeKind::Light => -1.0,
    };
    let on = if contrast_ratio(accent, ON_DARK) >= contrast_ratio(accent, ON_LIGHT) {
        ON_DARK
    } else {
        ON_LIGHT
    };
    [
        (Token::Accent, accent.to_owned()),
        (Token::AccentHover, adjust_lightness(accent, 0.05 * sign)),
        (Token::AccentActive, adjust_lightness(accent, -0.06 * sign)),
        (Token::AccentSoft, with_alpha(accent, 0.16)),
        (Token::TextOnAccent, on.to_owned()),
        (Token::MentionBg, with_alpha(accent, 0.1)),
        (Token::MentionBar, accent.to_owned()),
        (Token::MentionPillBg, with_alpha(accent, 0.22)),
        (Token::FocusRing, accent.to_owned()),
    ]
    .into_iter()
    .collect()
}

/// The accent as a text colour: its lightness is moved away from the backgrounds until it reaches
/// `min` contrast on all of them. Backgrounds that are not hex are ignored.
pub fn derive_accent_text(accent: &str, backgrounds: &[impl AsRef<str>], min: f64) -> String {
    let list: Vec<&str> = backgrounds
        .iter()
        .map(AsRef::as_ref)
        .filter(|b| parse_hex(b).is_some())
        .collect();
    let Some(first) = list.first().filter(|_| parse_hex(accent).is_some()) else {
        return accent.to_owned();
    };
    let passes = |c: &str| list.iter().all(|b| contrast_ratio(c, b) >= min);
    if passes(accent) {
        return accent.to_owned();
    }
    let lighter = contrast_ratio("#ffffff", first) >= contrast_ratio("#000000", first);
    let (step, end) = if lighter {
        (0.01, "#ffffff")
    } else {
        (-0.01, "#000000")
    };
    (1..=60)
        .map(|n| adjust_lightness(accent, step * f64::from(n)))
        .find(|c| passes(c))
        .unwrap_or_else(|| end.to_owned())
}

/// The opaque colours text sits on in a theme: the four text surfaces, the hover tint over each, and
/// the selected tint over the chat and the sidebar. Values that cannot be mixed are skipped.
pub fn text_surfaces(theme: &Theme) -> Vec<String> {
    let token = |t| theme.tokens.get_or_default(t);
    let mut out: Vec<String> = Vec::new();
    let mut add = |colour: String| {
        if !out.contains(&colour) {
            out.push(colour);
        }
    };
    for (surface, selectable) in [
        (Token::BgChat, true),
        (Token::BgSidebar, true),
        (Token::BgElevated, false),
        (Token::BgFloating, false),
    ] {
        let base = token(surface);
        if parse_hex(base).is_none() {
            continue;
        }
        add(base.to_lowercase());
        let tints = [
            Some(Token::BgHover),
            selectable.then_some(Token::BgSelected),
        ];
        for tint in tints.into_iter().flatten() {
            if let Some(mixed) = composite_over(token(tint), base) {
                add(mixed);
            }
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccentContext {
    pub accent: String,
    /// The chat background.
    pub background: String,
    pub surfaces: Vec<String>,
}

pub fn accent_context(theme: &Theme, accent: Option<&str>) -> AccentContext {
    AccentContext {
        accent: accent
            .unwrap_or_else(|| theme.tokens.get_or_default(Token::Accent))
            .to_owned(),
        background: theme.tokens.get_or_default(Token::BgChat).to_owned(),
        surfaces: text_surfaces(theme),
    }
}

/// `:root { … }`, or nothing without tokens.
fn token_block(tokens: &TokenMap) -> String {
    if tokens.is_empty() {
        return String::new();
    }
    let lines: Vec<String> = tokens
        .iter()
        .map(|(t, v)| format!("  {}: {v};", t.css_var()))
        .collect();
    format!(":root {{\n{}\n}}", lines.join("\n"))
}

impl Appearance {
    pub fn theme(&self) -> &Theme {
        find_theme(&self.theme_id, &self.extra_themes)
    }

    /// The theme's tokens with the accent override and the values the engine derives.
    pub fn theme_tokens(&self) -> TokenMap {
        let theme = self.theme();
        let context = accent_context(theme, self.accent.as_deref());
        let mut tokens = theme.tokens.clone();
        if let Some(accent) = self.accent.as_deref().filter(|a| !a.is_empty()) {
            for (token, value) in derive_accent_tokens(accent, theme.kind).iter() {
                tokens.set(token, value);
            }
        }
        let text = derive_accent_text(&context.accent, &context.surfaces, 4.5);
        tokens.set(Token::AccentText, text);
        // Text size is the one stored setting; every other size scales off this ratio.
        tokens.set(Token::FontScale, js::number(self.font_size / 15.0));
        tokens.set(Token::Zoom, js::number(effective_zoom(self.zoom)));
        tokens.set(Token::Saturation, js::number(self.saturation));
        tokens
    }

    /// The CSS of the theme: its token block, then its own CSS.
    pub fn theme_css(&self) -> String {
        let block = token_block(&self.theme_tokens());
        let parts = [block.as_str(), &self.theme().css];
        parts
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The three sheets in cascade order: theme, plugins, Custom CSS (guarded again here, whatever
    /// the caller did).
    pub fn sheets(&self) -> [String; 3] {
        [
            self.theme_css(),
            self.plugin_css.clone(),
            sanitize_user_css(&self.custom_css).css,
        ]
    }

    /// The attributes the web app sets on `<html>`.
    pub fn attributes(&self) -> Vec<(&'static str, String)> {
        let theme = self.theme();
        let mut out = vec![
            ("data-theme", theme.id.clone()),
            ("data-theme-kind", theme.kind.name().to_owned()),
        ];
        if self.shell == Shell::Tui {
            out.push(("data-shell", "tui".to_owned()));
        }
        match self.reduced_motion {
            ReducedMotion::System => {}
            ReducedMotion::On => out.push(("data-reduced-motion", "on".to_owned())),
            ReducedMotion::Off => out.push(("data-reduced-motion", "off".to_owned())),
        }
        if self.saturation < 1.0 {
            out.push(("data-saturation-adjusted", String::new()));
        }
        if self.strong_focus {
            out.push(("data-focus", "strong".to_owned()));
        }
        if self.large_targets {
            out.push(("data-targets", "large".to_owned()));
        }
        out
    }
}
