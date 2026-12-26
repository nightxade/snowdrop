//! The built-in themes: token overrides on top of the default sheet (which is Dusk).

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::palettes;
use crate::tokens::{Token, TokenMap};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeKind {
    #[default]
    Dark,
    Light,
}

impl ThemeKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub description: String,
    /// What the picker groups it under; `None` is Snowdrop's own.
    pub family: Option<String>,
    pub kind: ThemeKind,
    pub tokens: TokenMap,
    /// Extra CSS after the token block, for what tokens cannot say.
    pub css: String,
    /// Background, surface, text and accent, for theme cards.
    pub preview: [String; 4],
}

pub const DEFAULT_THEME_ID: &str = "dusk";
pub const SNOWDROP_FAMILY: &str = "Snowdrop";

/// The accent presets of Appearance, as value and label.
pub const ACCENT_PRESETS: &[(&str, &str)] = &[
    ("#5fbf9f", "Snowdrop"),
    ("#d4744a", "Copper"),
    ("#d99a2b", "Amber"),
    ("#7fa33f", "Moss"),
    ("#4a90d6", "Sky"),
    ("#6f74dc", "Indigo"),
    ("#a066d3", "Violet"),
    ("#d65a86", "Rose"),
    ("#8e98a8", "Slate"),
];

struct Own {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    kind: ThemeKind,
    tokens: &'static [(Token, &'static str)],
    css: &'static str,
    preview: [&'static str; 4],
}

impl Own {
    fn theme(&self) -> Theme {
        Theme {
            id: self.id.to_owned(),
            name: self.name.to_owned(),
            description: self.description.to_owned(),
            family: None,
            kind: self.kind,
            tokens: self.tokens.iter().copied().collect(),
            css: self.css.to_owned(),
            preview: self.preview.map(str::to_owned),
        }
    }
}

const OWN: &[Own] = &[
    Own {
        id: "dusk",
        name: "Dusk",
        description: "Cool winter-dusk neutrals with a snowdrop-green accent. The default.",
        kind: ThemeKind::Dark,
        tokens: &[],
        css: "",
        preview: ["#0f1115", "#1a1d23", "#e6e8eb", "#5fbf9f"],
    },
    Own {
        id: "midnight",
        name: "Midnight",
        description: "True black surfaces for OLED screens and late nights.",
        kind: ThemeKind::Dark,
        tokens: &[
            (Token::BgRail, "#000000"),
            (Token::BgSidebar, "#050506"),
            (Token::BgChat, "#000000"),
            (Token::BgElevated, "#0e0f11"),
            (Token::BgFloating, "#0a0a0b"),
            (Token::BgInput, "#0e0f11"),
            (Token::BgHover, "rgba(255, 255, 255, 0.05)"),
            (Token::BgActive, "rgba(255, 255, 255, 0.09)"),
            (Token::BgSelected, "rgba(255, 255, 255, 0.11)"),
            (Token::Border, "rgba(255, 255, 255, 0.08)"),
            (Token::BorderStrong, "rgba(255, 255, 255, 0.14)"),
            (Token::CodeBg, "#0b0c0e"),
            (Token::SpoilerBg, "#2c2e33"),
            (Token::TextFaint, "#8a8d92"),
        ],
        css: "",
        preview: ["#000000", "#0e0f11", "#e6e8eb", "#5fbf9f"],
    },
    Own {
        id: "linen",
        name: "Linen",
        description: "A warm paper-toned light theme.",
        kind: ThemeKind::Light,
        tokens: &[
            (Token::BgRail, "#e4ded5"),
            (Token::BgSidebar, "#eee9e2"),
            (Token::BgChat, "#faf8f4"),
            (Token::BgElevated, "#ffffff"),
            (Token::BgFloating, "#ffffff"),
            (Token::BgInput, "#efebe4"),
            (Token::BgHover, "rgba(40, 30, 20, 0.05)"),
            (Token::BgActive, "rgba(40, 30, 20, 0.08)"),
            (Token::BgSelected, "rgba(40, 30, 20, 0.1)"),
            (Token::BgOverlay, "rgba(30, 24, 18, 0.45)"),
            (Token::Border, "rgba(40, 30, 20, 0.1)"),
            (Token::BorderStrong, "rgba(40, 30, 20, 0.18)"),
            (Token::Text, "#26221f"),
            (Token::TextStrong, "#0d0b0a"),
            (Token::TextMuted, "#534e4a"),
            (Token::TextFaint, "#605a55"),
            (Token::TextOnAccent, "#ffffff"),
            (Token::TextLink, "#21634a"),
            (Token::Accent, "#2e7a5e"),
            (Token::AccentHover, "#1c6b50"),
            (Token::AccentActive, "#155a42"),
            (Token::AccentSoft, "rgba(46, 122, 94, 0.14)"),
            (Token::Danger, "#b3203f"),
            (Token::DangerStrong, "#b3203f"),
            (Token::DangerSoft, "rgba(196, 47, 76, 0.12)"),
            (Token::Success, "#1c8456"),
            (Token::Warning, "#855400"),
            (Token::Info, "#1f6fb2"),
            (Token::MentionBg, "rgba(46, 122, 94, 0.1)"),
            (Token::MentionBar, "#2e7a5e"),
            (Token::MentionPillBg, "rgba(46, 122, 94, 0.16)"),
            (Token::MentionPillText, "#215f47"),
            (Token::CodeBg, "#efeae2"),
            (Token::SpoilerBg, "#cfc7bd"),
            (Token::HighlightBg, "rgba(245, 180, 74, 0.25)"),
            (Token::FocusRing, "#2e7a5e"),
            (Token::ScrollbarThumb, "rgba(40, 30, 20, 0.22)"),
            (
                Token::ShadowMenu,
                "0 8px 24px rgba(40, 30, 20, 0.14), 0 0 0 1px rgba(40, 30, 20, 0.08)",
            ),
            (
                Token::ShadowPopout,
                "0 12px 32px rgba(40, 30, 20, 0.16), 0 0 0 1px rgba(40, 30, 20, 0.08)",
            ),
            (
                Token::ShadowModal,
                "0 24px 64px rgba(40, 30, 20, 0.22), 0 0 0 1px rgba(40, 30, 20, 0.08)",
            ),
        ],
        css: "",
        preview: ["#e4ded5", "#faf8f4", "#26221f", "#2e7a5e"],
    },
    Own {
        id: "high-contrast",
        name: "High Contrast",
        description: "Maximum legibility: black surfaces, bright text, strong outlines.",
        kind: ThemeKind::Dark,
        tokens: &[
            (Token::BgRail, "#000000"),
            (Token::BgSidebar, "#000000"),
            (Token::BgChat, "#000000"),
            (Token::BgElevated, "#111111"),
            (Token::BgFloating, "#000000"),
            (Token::BgInput, "#111111"),
            (Token::BgHover, "rgba(255, 255, 255, 0.12)"),
            (Token::BgActive, "rgba(255, 255, 255, 0.2)"),
            (Token::BgSelected, "rgba(255, 255, 255, 0.24)"),
            (Token::Border, "rgba(255, 255, 255, 0.4)"),
            (Token::BorderStrong, "rgba(255, 255, 255, 0.7)"),
            (Token::Text, "#ffffff"),
            (Token::TextStrong, "#ffffff"),
            (Token::TextMuted, "#d6d6d6"),
            (Token::TextFaint, "#b5b5b5"),
            (Token::TextLink, "#b8f0d8"),
            (Token::Accent, "#7fd6b0"),
            (Token::AccentHover, "#94e5c2"),
            (Token::AccentActive, "#5fbf9f"),
            (Token::AccentSoft, "rgba(127, 214, 176, 0.28)"),
            (Token::Danger, "#ff6b87"),
            (Token::DangerStrong, "#ff6b87"),
            (Token::TextOnDanger, "#000000"),
            (Token::Success, "#4df0a8"),
            (Token::Warning, "#ffcc66"),
            (Token::MentionBg, "rgba(127, 214, 176, 0.2)"),
            (Token::MentionBar, "#7fd6b0"),
            (Token::MentionPillText, "#ffffff"),
            (Token::CodeBg, "#1a1a1a"),
            (Token::SpoilerBg, "#5a5a5a"),
            (Token::FocusRing, "#ffffff"),
            (Token::ScrollbarThumb, "rgba(255, 255, 255, 0.5)"),
        ],
        css: ":root { --snowdrop-shadow-menu: 0 0 0 2px #ffffff; --snowdrop-shadow-popout: 0 0 0 2px #ffffff; --snowdrop-shadow-modal: 0 0 0 2px #ffffff; }",
        preview: ["#000000", "#111111", "#ffffff", "#7fd6b0"],
    },
];

static BUILTIN: LazyLock<Vec<Theme>> = LazyLock::new(|| {
    let palettes = palettes::palette_themes().iter().map(|p| p.theme.clone());
    OWN.iter().map(Own::theme).chain(palettes).collect()
});

/// Snowdrop's own four first, then the palette families.
pub fn builtin_themes() -> &'static [Theme] {
    &BUILTIN
}

/// The default theme.
pub fn dusk() -> &'static Theme {
    &BUILTIN[0]
}

/// The built-in or `extra` theme of this id, or Dusk.
pub fn find_theme<'a>(id: &str, extra: &'a [Theme]) -> &'a Theme {
    builtin_themes()
        .iter()
        .chain(extra)
        .find(|t| t.id == id)
        .unwrap_or_else(|| dusk())
}

/// Themes grouped by family, in the order they first appear.
pub fn group_by_family<'a>(
    themes: impl IntoIterator<Item = &'a Theme>,
) -> Vec<(&'a str, Vec<&'a Theme>)> {
    let mut groups: Vec<(&str, Vec<&Theme>)> = Vec::new();
    for theme in themes {
        let family = theme.family.as_deref().unwrap_or(SNOWDROP_FAMILY);
        match groups.iter_mut().find(|(name, _)| *name == family) {
            Some((_, members)) => members.push(theme),
            None => groups.push((family, vec![theme])),
        }
    }
    groups
}
