//! Every design token: its name, its value in the default theme (Dusk, `tokens.css`) and what the
//! TUI shell puts in its place (`tui/tokens.css`). A test holds this table against both sheets.

use std::fmt;

use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

macro_rules! tokens {
    ($($variant:ident => $name:literal, $default:literal, $tui:expr;)*) => {
        /// A design token, set in CSS as `--snowdrop-<name>`.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Token {
            $($variant,)*
        }

        impl Token {
            /// All tokens, in the order exports write them.
            pub const ALL: &[Self] = &[$(Self::$variant,)*];

            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            /// The value in `tokens.css`.
            pub const fn default_value(self) -> &'static str {
                match self {
                    $(Self::$variant => $default,)*
                }
            }

            /// The value the TUI shell sets instead, which beats the theme's.
            pub const fn tui_value(self) -> Option<&'static str> {
                match self {
                    $(Self::$variant => $tui,)*
                }
            }

            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

tokens! {
    BgRail => "bg-rail", "#0f1115", None;
    BgSidebar => "bg-sidebar", "#14171c", None;
    BgChat => "bg-chat", "#1a1d23", None;
    BgElevated => "bg-elevated", "#21252c", None;
    BgFloating => "bg-floating", "#0b0d10", None;
    BgInput => "bg-input", "#21252c", None;
    BgHover => "bg-hover", "rgba(255, 255, 255, 0.04)", None;
    BgActive => "bg-active", "rgba(255, 255, 255, 0.08)", None;
    BgSelected => "bg-selected", "rgba(255, 255, 255, 0.1)", None;
    BgOverlay => "bg-overlay", "rgba(5, 7, 10, 0.72)", None;
    Border => "border", "rgba(255, 255, 255, 0.06)", None;
    BorderStrong => "border-strong", "rgba(255, 255, 255, 0.12)", None;
    Text => "text", "#e6e8eb", None;
    TextStrong => "text-strong", "#ffffff", None;
    TextMuted => "text-muted", "#aaadb2", None;
    TextFaint => "text-faint", "#9b9ea4", None;
    TextOnAccent => "text-on-accent", "#08130e", None;
    TextOnAvatar => "text-on-avatar", "#ffffff", None;
    TextOnDanger => "text-on-danger", "#ffffff", None;
    TextLink => "text-link", "#79cfae", None;
    Accent => "accent", "#5fbf9f", None;
    AccentHover => "accent-hover", "#70cfaf", None;
    AccentActive => "accent-active", "#4bac8d", None;
    AccentSoft => "accent-soft", "rgba(95, 191, 159, 0.16)", None;
    AccentText => "accent-text", "#5fbf9f", None;
    Danger => "danger", "#f26781", None;
    DangerStrong => "danger-strong", "#c93553", None;
    DangerSoft => "danger-soft", "rgba(240, 80, 110, 0.14)", None;
    Success => "success", "#3ccf91", None;
    Warning => "warning", "#f5b44a", None;
    Info => "info", "#6ab7ff", None;
    MentionBg => "mention-bg", "rgba(95, 191, 159, 0.1)", None;
    MentionBar => "mention-bar", "#5fbf9f", None;
    MentionPillBg => "mention-pill-bg", "rgba(95, 191, 159, 0.22)", None;
    MentionPillText => "mention-pill-text", "#c9f0e0", None;
    CodeBg => "code-bg", "#11141a", None;
    SpoilerBg => "spoiler-bg", "#393e47", None;
    HighlightBg => "highlight-bg", "rgba(245, 180, 74, 0.14)", None;
    FocusRing => "focus-ring", "#5fbf9f", None;
    ScrollbarThumb => "scrollbar-thumb", "rgba(255, 255, 255, 0.14)", None;
    Avatar1 => "avatar-1", "#bd523c", None;
    Avatar2 => "avatar-2", "#a95b1a", None;
    Avatar3 => "avatar-3", "#806d12", None;
    Avatar4 => "avatar-4", "#4a8028", None;
    Avatar5 => "avatar-5", "#218055", None;
    Avatar6 => "avatar-6", "#1c7b7a", None;
    Avatar7 => "avatar-7", "#2878a8", None;
    Avatar8 => "avatar-8", "#4a68c4", None;
    Avatar9 => "avatar-9", "#7059c7", None;
    Avatar10 => "avatar-10", "#9150b3", None;
    Avatar11 => "avatar-11", "#b24b8a", None;
    Avatar12 => "avatar-12", "#c14b62", None;
    Space0 => "space-0", "0", None;
    Space1 => "space-1", "2px", None;
    Space2 => "space-2", "4px", None;
    Space3 => "space-3", "8px", None;
    Space4 => "space-4", "12px", None;
    Space5 => "space-5", "16px", None;
    Space6 => "space-6", "20px", None;
    Space7 => "space-7", "24px", None;
    Space8 => "space-8", "32px", None;
    Space9 => "space-9", "48px", None;
    Radius2xs => "radius-2xs", "2px", Some("0px");
    RadiusXs => "radius-xs", "4px", Some("2px");
    RadiusTile => "radius-tile", "14px", Some("2px");
    RadiusSm => "radius-sm", "8px", Some("2px");
    RadiusMd => "radius-md", "12px", Some("2px");
    RadiusLg => "radius-lg", "16px", Some("2px");
    RadiusFull => "radius-full", "9999px", Some("2px");
    RailWidth => "rail-width", "72px", Some("20ch");
    SidebarWidth => "sidebar-width", "248px", Some("28ch");
    MembersWidth => "members-width", "248px", Some("26ch");
    HeaderHeight => "header-height", "48px", Some("calc(var(--snowdrop-tui-row) + 2 * var(--snowdrop-tui-pad-y))");
    TileSize => "tile-size", "48px", None;
    PaneBorder => "pane-border", "var(--snowdrop-text-faint)", None;
    PaneBorderFocus => "pane-border-focus", "var(--snowdrop-accent)", None;
    PaneRadius => "pane-radius", "4px", None;
    PaneTitleColor => "pane-title-color", "var(--snowdrop-text-muted)", None;
    TuiGap => "tui-gap", "8px", None;
    TuiPadX => "tui-pad-x", "1ch", None;
    TuiPadY => "tui-pad-y", "4px", None;
    TuiRow => "tui-row", "1.6em", None;
    TuiTypeScale => "tui-type-scale", "1", None;
    FontSans => "font-sans", "'Inter Variable', system-ui, -apple-system, 'Segoe UI', sans-serif", Some("var(--snowdrop-font-mono)");
    FontMono => "font-mono", "'JetBrains Mono Variable', ui-monospace, 'SFMono-Regular', monospace", None;
    FontScale => "font-scale", "1", None;
    FontSizeXs => "font-size-xs", "calc(11px * var(--snowdrop-font-scale))", Some("calc(10px * var(--snowdrop-font-scale) * var(--snowdrop-tui-type-scale))");
    FontSizeSm => "font-size-sm", "calc(12px * var(--snowdrop-font-scale))", Some("calc(11px * var(--snowdrop-font-scale) * var(--snowdrop-tui-type-scale))");
    FontSizeUi => "font-size-ui", "calc(14px * var(--snowdrop-font-scale))", Some("calc(12px * var(--snowdrop-font-scale) * var(--snowdrop-tui-type-scale))");
    FontSizeMessage => "font-size-message", "calc(15px * var(--snowdrop-font-scale))", Some("calc(13px * var(--snowdrop-font-scale) * var(--snowdrop-tui-type-scale))");
    FontSizeHeader => "font-size-header", "calc(16px * var(--snowdrop-font-scale))", Some("calc(14px * var(--snowdrop-font-scale) * var(--snowdrop-tui-type-scale))");
    FontSizeTitle => "font-size-title", "calc(20px * var(--snowdrop-font-scale))", Some("calc(17px * var(--snowdrop-font-scale) * var(--snowdrop-tui-type-scale))");
    FontSizeDisplay => "font-size-display", "calc(28px * var(--snowdrop-font-scale))", Some("calc(24px * var(--snowdrop-font-scale) * var(--snowdrop-tui-type-scale))");
    FontSizeHero => "font-size-hero", "calc(40px * var(--snowdrop-font-scale))", Some("calc(35px * var(--snowdrop-font-scale) * var(--snowdrop-tui-type-scale))");
    FontSizeEmojiSm => "font-size-emoji-sm", "calc(18px * var(--snowdrop-font-scale))", Some("calc(16px * var(--snowdrop-font-scale) * var(--snowdrop-tui-type-scale))");
    FontSizeEmoji => "font-size-emoji", "calc(22px * var(--snowdrop-font-scale))", Some("calc(19px * var(--snowdrop-font-scale) * var(--snowdrop-tui-type-scale))");
    LineHeightMessage => "line-height-message", "1.375", Some("1.4");
    LineHeightUi => "line-height-ui", "1.3", Some("1.25");
    FontWeightRegular => "font-weight-regular", "400", None;
    FontWeightMedium => "font-weight-medium", "500", None;
    FontWeightSemibold => "font-weight-semibold", "600", None;
    FontWeightBold => "font-weight-bold", "700", None;
    TrackingLabel => "tracking-label", "0.02em", None;
    ShadowMenu => "shadow-menu", "0 8px 24px rgba(0, 0, 0, 0.45), 0 0 0 1px rgba(255, 255, 255, 0.05)", Some("none");
    ShadowPopout => "shadow-popout", "0 12px 32px rgba(0, 0, 0, 0.5), 0 0 0 1px rgba(255, 255, 255, 0.05)", Some("none");
    ShadowModal => "shadow-modal", "0 24px 64px rgba(0, 0, 0, 0.6), 0 0 0 1px rgba(255, 255, 255, 0.06)", Some("none");
    Ease => "ease", "cubic-bezier(0.2, 0.8, 0.2, 1)", None;
    DurationFast => "duration-fast", "120ms", None;
    DurationBase => "duration-base", "160ms", None;
    DurationSlow => "duration-slow", "200ms", None;
    Saturation => "saturation", "1", None;
    Zoom => "zoom", "0.9", None;
    QrInk => "qr-ink", "#000000", None;
    QrPaper => "qr-paper", "#ffffff", None;
}
// end of table

/// The prefix of every token's custom property.
pub const PREFIX: &str = "--snowdrop-";

impl Token {
    /// The custom property, `--snowdrop-<name>`.
    pub fn css_var(self) -> String {
        format!("{PREFIX}{}", self.name())
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Token values in the order they were set; setting one again keeps its place. CSS blocks and
/// exported files are written in this order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenMap(Vec<(Token, String)>);

impl TokenMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, token: Token) -> Option<&str> {
        let found = self.0.iter().find(|(t, _)| *t == token);
        found.map(|(_, value)| value.as_str())
    }

    /// The theme's value, or the default theme's.
    pub fn get_or_default(&self, token: Token) -> &str {
        self.get(token).unwrap_or_else(|| token.default_value())
    }

    pub fn set(&mut self, token: Token, value: impl Into<String>) {
        let value = value.into();
        match self.0.iter_mut().find(|(t, _)| *t == token) {
            Some(entry) => entry.1 = value,
            None => self.0.push((token, value)),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (Token, &str)> {
        self.0.iter().map(|(token, value)| (*token, value.as_str()))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<V: Into<String>> FromIterator<(Token, V)> for TokenMap {
    fn from_iter<I: IntoIterator<Item = (Token, V)>>(entries: I) -> Self {
        let mut map = Self::new();
        for (token, value) in entries {
            map.set(token, value);
        }
        map
    }
}

impl Serialize for TokenMap {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (token, value) in self.iter() {
            map.serialize_entry(token.name(), value)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for TokenMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries;
        impl<'de> Visitor<'de> for Entries {
            type Value = TokenMap;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object of token names to values")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<TokenMap, A::Error> {
                let mut map = TokenMap::new();
                while let Some((name, value)) = access.next_entry::<String, String>()? {
                    let token = Token::from_name(&name).ok_or_else(|| {
                        serde::de::Error::custom(format!("unknown token {name:?}"))
                    })?;
                    map.set(token, value);
                }
                Ok(map)
            }
        }
        deserializer.deserialize_map(Entries)
    }
}
