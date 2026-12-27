//! The user's settings, persisted and versioned.
//!
//! Each section is read field by field against its default, so a corrupted or half-written value
//! costs that field and not the whole of it.

use std::fmt;
use std::rc::Rc;

use indexmap::IndexMap;
use snowdrop_domain::text::{trim, utf16_len};
use snowdrop_theme::custom::CustomTheme;
use snowdrop_theme::engine::{ReducedMotion, Shell};
use snowdrop_theme::sanitize::sanitize_user_css;
use snowdrop_theme::zoom::{ZOOM_MAX, ZOOM_MIN};
use snowdrop_theme::{DEFAULT_THEME_ID, ThemeKind, builtin_themes};

use super::spaces::truncate_units;
use crate::records::{Json, Schema};

pub const DEFAULT_DAEMON_URL: &str = "/signal-cli";
const DEFAULT_EXTERNAL_URL: &str = "http://127.0.0.1:8080";
/// The daemon URL of version 1, which a browser could not use.
const LEGACY_DAEMON_URL: &str = "http://127.0.0.1:8080";
/// In UTF-16 units.
const PATH_MAX: usize = 4096;
const THEME_NAME_MAX: usize = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotificationMode {
    #[default]
    All,
    Mentions,
    None,
}

/// How the desktop app reaches signal-cli.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DaemonMode {
    #[default]
    Spawn,
    External,
}

#[derive(Clone, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "each is a switch of its own")]
pub struct Appearance {
    pub theme_id: String,
    /// `#rrggbb` over the theme's own accent.
    pub accent: Option<String>,
    pub shell: Shell,
    /// The message text size in pixels, 12 to 24; the rest of the interface scales with it.
    pub font_size: u8,
    /// The number the user sees: 1 is "100%".
    pub zoom: f64,
    /// 0 to 1.
    pub saturation: f64,
    pub reduced_motion: ReducedMotion,
    pub show_avatars: bool,
    pub clock24h: bool,
    pub strong_focus: bool,
    pub large_targets: bool,
    /// Home lists direct chats and groups apart.
    pub split_home_by_type: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Notifications {
    pub enabled: bool,
    pub mode: NotificationMode,
    pub sound: bool,
    pub show_preview: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "each is a switch of its own")]
pub struct Behaviour {
    pub enter_to_send: bool,
    pub send_typing_indicators: bool,
    pub send_read_receipts: bool,
    /// Shows delivered and read marks. Apart from `send_read_receipts`: receiving does not
    /// depend on sending.
    pub show_read_receipts: bool,
    pub markdown: bool,
    /// The app fetches the page itself, so the linked site sees this device.
    pub link_previews: bool,
    pub focus_composer_on_open: bool,
    pub verbose_logging: bool,
    pub close_to_tray: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct DesktopConnection {
    pub mode: DaemonMode,
    pub binary_path: String,
    pub account: String,
    pub external_url: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Connection {
    /// Chosen on the welcome screen.
    pub backend: Option<String>,
    pub daemon_url: String,
    /// In multi-account mode; `None` is the only or first one.
    pub account: Option<String>,
    /// Demo only.
    pub mock_liveliness: bool,
    pub desktop: DesktopConnection,
}

#[derive(Clone, Default, PartialEq)]
pub struct PluginEntry {
    /// `None` until the user toggles the plugin, so that its own default applies.
    pub enabled: Option<bool>,
    pub settings: IndexMap<String, Json>,
}

#[derive(Clone, PartialEq)]
pub struct Settings {
    pub appearance: Appearance,
    pub notifications: Notifications,
    pub behaviour: Behaviour,
    pub connection: Connection,
    /// Command id to key chord; an empty chord is unbound.
    pub keybinds: IndexMap<String, String>,
    pub plugins: IndexMap<String, PluginEntry>,
    /// Applied last.
    pub custom_css: String,
    pub custom_themes: Vec<CustomTheme>,
}

macro_rules! quiet_debug {
    ($($name:ident),*) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )*};
}

quiet_debug!(
    Appearance,
    Notifications,
    Behaviour,
    DesktopConnection,
    Connection,
    PluginEntry,
    Settings
);

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme_id: DEFAULT_THEME_ID.to_owned(),
            accent: None,
            shell: Shell::Standard,
            font_size: 15,
            zoom: 1.0,
            saturation: 1.0,
            reduced_motion: ReducedMotion::System,
            show_avatars: true,
            clock24h: true,
            strong_focus: false,
            large_targets: false,
            split_home_by_type: false,
        }
    }
}

impl Default for Notifications {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: NotificationMode::All,
            sound: true,
            show_preview: true,
        }
    }
}

impl Default for Behaviour {
    fn default() -> Self {
        Self {
            enter_to_send: true,
            send_typing_indicators: true,
            send_read_receipts: true,
            show_read_receipts: true,
            markdown: true,
            link_previews: true,
            focus_composer_on_open: false,
            verbose_logging: false,
            close_to_tray: true,
        }
    }
}

impl Default for DesktopConnection {
    fn default() -> Self {
        Self {
            mode: DaemonMode::Spawn,
            binary_path: String::new(),
            account: String::new(),
            external_url: DEFAULT_EXTERNAL_URL.to_owned(),
        }
    }
}

impl Default for Connection {
    fn default() -> Self {
        Self {
            backend: None,
            daemon_url: DEFAULT_DAEMON_URL.to_owned(),
            account: None,
            mock_liveliness: true,
            desktop: DesktopConnection::default(),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: Appearance::default(),
            notifications: Notifications::default(),
            behaviour: Behaviour::default(),
            connection: Connection::default(),
            keybinds: IndexMap::new(),
            plugins: IndexMap::new(),
            custom_css: String::new(),
            custom_themes: Vec::new(),
        }
    }
}

impl Settings {
    /// `None` removes the override. One set again moves to the end.
    pub fn set_keybind(&mut self, command: &str, keys: Option<&str>) {
        self.keybinds.shift_remove(command);
        if let Some(keys) = keys {
            self.keybinds.insert(command.to_owned(), keys.to_owned());
        }
    }

    pub fn set_plugin_enabled(&mut self, plugin: &str, enabled: bool) {
        self.plugins.entry(plugin.to_owned()).or_default().enabled = Some(enabled);
    }

    pub fn set_plugin_setting(&mut self, plugin: &str, key: &str, value: Json) {
        let entry = self.plugins.entry(plugin.to_owned()).or_default();
        entry.settings.insert(key.to_owned(), value);
    }

    /// Drops the stored values, so that the plugin's defaults apply. `keep` names those that
    /// stay, such as "the introduction was shown".
    pub fn reset_plugin_settings(&mut self, plugin: &str, keep: &[&str]) {
        if let Some(entry) = self.plugins.get_mut(plugin) {
            entry.settings.retain(|key, _| keep.contains(&key.as_str()));
        }
    }

    /// Adds, or replaces the one with its id.
    pub fn save_custom_theme(&mut self, theme: CustomTheme) {
        match self.custom_themes.iter_mut().find(|t| t.id == theme.id) {
            Some(held) => *held = theme,
            None => self.custom_themes.push(theme),
        }
    }

    pub fn remove_custom_theme(&mut self, id: &str) {
        self.custom_themes.retain(|t| t.id != id);
        // So that removing the theme in use leaves the app themed.
        if self.appearance.theme_id == id {
            DEFAULT_THEME_ID.clone_into(&mut self.appearance.theme_id);
        }
    }

    pub fn reset_keybinds(&mut self) {
        self.keybinds.clear();
    }

    /// The look and the customisations go back to their defaults. Notification and privacy
    /// switches, the accessibility options and the connection stay.
    pub fn reset(&mut self) {
        let old = std::mem::take(self);
        self.appearance.reduced_motion = old.appearance.reduced_motion;
        self.appearance.strong_focus = old.appearance.strong_focus;
        self.appearance.large_targets = old.appearance.large_targets;
        self.notifications = old.notifications;
        self.behaviour = old.behaviour;
        self.connection = old.connection;
    }
}

fn flag(section: &Json, key: &str, fallback: bool) -> bool {
    section.get(key).and_then(Json::as_bool).unwrap_or(fallback)
}

fn text_of<'a>(section: &'a Json, key: &str) -> Option<&'a str> {
    section.get(key).and_then(Json::as_str)
}

fn number(section: &Json, key: &str, fallback: f64, min: f64, max: f64) -> f64 {
    section
        .get(key)
        .and_then(Json::as_f64)
        .filter(|n| n.is_finite())
        .map_or(fallback, |n| n.clamp(min, max))
}

fn is_word(text: &str, max: usize, starts: fn(char) -> bool) -> bool {
    let rest = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    text.len() <= max && text.starts_with(starts) && text.chars().all(rest)
}

fn is_theme_id(id: &str) -> bool {
    is_word(id, 48, |c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

fn is_backend_kind(kind: &str) -> bool {
    is_word(kind, 32, |c| c.is_ascii_lowercase())
}

fn is_hex_colour(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

impl Appearance {
    /// Whether the messages show who wrote them with a picture. A terminal's look has no room.
    pub fn has_pictures_in_chats(&self) -> bool {
        self.show_avatars && self.shell != Shell::Tui
    }

    /// Field by field. The theme id is checked for its syntax only: which themes there are is
    /// the caller's business.
    pub fn parse(a: &Json) -> Self {
        let d = Self::default();
        let font_size = number(a, "fontSize", f64::from(d.font_size), 12.0, 24.0).round();
        Self {
            theme_id: text_of(a, "themeId")
                .filter(|id| is_theme_id(id))
                .map_or(d.theme_id, str::to_owned),
            accent: text_of(a, "accent")
                .filter(|c| is_hex_colour(c))
                .map(str::to_owned),
            shell: match text_of(a, "shell") {
                Some("standard") => Shell::Standard,
                Some("tui") => Shell::Tui,
                _ => d.shell,
            },
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a whole number from 12 to 24"
            )]
            font_size: font_size as u8,
            zoom: number(a, "zoom", d.zoom, ZOOM_MIN, ZOOM_MAX),
            saturation: number(a, "saturation", d.saturation, 0.0, 1.0),
            reduced_motion: match text_of(a, "reducedMotion") {
                Some("system") => ReducedMotion::System,
                Some("on") => ReducedMotion::On,
                Some("off") => ReducedMotion::Off,
                _ => d.reduced_motion,
            },
            // The old key counts, so that an explicit off stays off.
            show_avatars: flag(
                a,
                "showAvatars",
                flag(a, "showAvatarsInCompact", d.show_avatars),
            ),
            clock24h: flag(a, "clock24h", d.clock24h),
            strong_focus: flag(a, "strongFocus", d.strong_focus),
            large_targets: flag(a, "largeTargets", d.large_targets),
            split_home_by_type: flag(a, "splitHomeByType", d.split_home_by_type),
        }
    }

    pub(crate) fn to_json(&self) -> Json {
        let shell = match self.shell {
            Shell::Standard => "standard",
            Shell::Tui => "tui",
        };
        let motion = match self.reduced_motion {
            ReducedMotion::System => "system",
            ReducedMotion::On => "on",
            ReducedMotion::Off => "off",
        };
        Json::object([
            ("themeId", Json::from(self.theme_id.as_str())),
            ("accent", Json::from(self.accent.as_deref())),
            ("shell", Json::from(shell)),
            ("fontSize", Json::from(self.font_size)),
            ("zoom", Json::from(self.zoom)),
            ("saturation", Json::from(self.saturation)),
            ("reducedMotion", Json::from(motion)),
            ("showAvatars", Json::from(self.show_avatars)),
            ("clock24h", Json::from(self.clock24h)),
            ("strongFocus", Json::from(self.strong_focus)),
            ("largeTargets", Json::from(self.large_targets)),
            ("splitHomeByType", Json::from(self.split_home_by_type)),
        ])
    }
}

impl Notifications {
    pub fn parse(n: &Json) -> Self {
        let d = Self::default();
        Self {
            enabled: flag(n, "enabled", d.enabled),
            mode: match text_of(n, "mode") {
                Some("all") => NotificationMode::All,
                Some("mentions") => NotificationMode::Mentions,
                Some("none") => NotificationMode::None,
                _ => d.mode,
            },
            sound: flag(n, "sound", d.sound),
            show_preview: flag(n, "showPreview", d.show_preview),
        }
    }

    pub(crate) fn to_json(self) -> Json {
        let mode = match self.mode {
            NotificationMode::All => "all",
            NotificationMode::Mentions => "mentions",
            NotificationMode::None => "none",
        };
        Json::object([
            ("enabled", Json::from(self.enabled)),
            ("mode", Json::from(mode)),
            ("sound", Json::from(self.sound)),
            ("showPreview", Json::from(self.show_preview)),
        ])
    }
}

impl Behaviour {
    pub fn parse(b: &Json) -> Self {
        let d = Self::default();
        Self {
            enter_to_send: flag(b, "enterToSend", d.enter_to_send),
            send_typing_indicators: flag(b, "sendTypingIndicators", d.send_typing_indicators),
            send_read_receipts: flag(b, "sendReadReceipts", d.send_read_receipts),
            show_read_receipts: flag(b, "showReadReceipts", d.show_read_receipts),
            markdown: flag(b, "markdown", d.markdown),
            link_previews: flag(b, "linkPreviews", d.link_previews),
            focus_composer_on_open: flag(b, "focusComposerOnOpen", d.focus_composer_on_open),
            verbose_logging: flag(b, "verboseLogging", d.verbose_logging),
            close_to_tray: flag(b, "closeToTray", d.close_to_tray),
        }
    }

    pub(crate) fn to_json(self) -> Json {
        Json::object(
            [
                ("enterToSend", self.enter_to_send),
                ("sendTypingIndicators", self.send_typing_indicators),
                ("sendReadReceipts", self.send_read_receipts),
                ("showReadReceipts", self.show_read_receipts),
                ("markdown", self.markdown),
                ("linkPreviews", self.link_previews),
                ("focusComposerOnOpen", self.focus_composer_on_open),
                ("verboseLogging", self.verbose_logging),
                ("closeToTray", self.close_to_tray),
            ]
            .map(|(key, on)| (key, Json::from(on))),
        )
    }
}

impl DesktopConnection {
    /// Shape and length only; whatever uses a path or a URL checks it first.
    fn parse(value: &Json) -> Self {
        let d = Self::default();
        let text = |key: &str, fallback: String| {
            text_of(value, key)
                .filter(|t| utf16_len(t) <= PATH_MAX)
                .map_or(fallback, str::to_owned)
        };
        let url = text("externalUrl", d.external_url.clone());
        let url = trim(&url);
        Self {
            mode: match text_of(value, "mode") {
                Some("external") => DaemonMode::External,
                _ => DaemonMode::Spawn,
            },
            binary_path: text("binaryPath", d.binary_path),
            account: text("account", d.account),
            external_url: if url.is_empty() {
                d.external_url
            } else {
                url.to_owned()
            },
        }
    }

    fn to_json(&self) -> Json {
        let mode = match self.mode {
            DaemonMode::Spawn => "spawn",
            DaemonMode::External => "external",
        };
        Json::object([
            ("mode", Json::from(mode)),
            ("binaryPath", Json::from(self.binary_path.as_str())),
            ("account", Json::from(self.account.as_str())),
            ("externalUrl", Json::from(self.external_url.as_str())),
        ])
    }
}

impl Connection {
    fn parse(c: &Json, known: &dyn Fn(&str) -> bool) -> Self {
        let d = Self::default();
        Self {
            backend: text_of(c, "backend")
                .filter(|kind| is_backend_kind(kind) && known(kind))
                .map(str::to_owned),
            daemon_url: text_of(c, "daemonUrl")
                .map(trim)
                .filter(|url| !url.is_empty())
                .map_or(d.daemon_url, str::to_owned),
            account: text_of(c, "account")
                .filter(|a| !a.is_empty())
                .map(str::to_owned),
            mock_liveliness: flag(c, "mockLiveliness", d.mock_liveliness),
            desktop: DesktopConnection::parse(c.get("desktop").unwrap_or(&Json::Null)),
        }
    }

    pub(crate) fn to_json(&self) -> Json {
        Json::object([
            ("backend", Json::from(self.backend.as_deref())),
            ("daemonUrl", Json::from(self.daemon_url.as_str())),
            ("account", Json::from(self.account.as_deref())),
            ("mockLiveliness", Json::from(self.mock_liveliness)),
            ("desktop", self.desktop.to_json()),
        ])
    }
}

/// Command id to chord; anything that is not a chord is dropped.
pub fn parse_keybinds(value: &Json) -> IndexMap<String, String> {
    value
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, keys)| Some((id.clone(), keys.as_str()?.to_owned())))
        .collect()
}

pub(crate) fn strings_to_json(strings: &IndexMap<String, String>) -> Json {
    let fields = strings.iter();
    Json::object(fields.map(|(k, v)| (k.as_str(), Json::from(v.as_str()))))
}

fn parse_plugins(value: &Json) -> IndexMap<String, PluginEntry> {
    value
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, entry)| entry.as_object().is_some())
        .map(|(id, entry)| {
            let settings = entry.get("settings").and_then(Json::as_object);
            let entry = PluginEntry {
                enabled: entry.get("enabled").and_then(Json::as_bool),
                settings: settings.cloned().unwrap_or_default(),
            };
            (id.clone(), entry)
        })
        .collect()
}

/// Structural checks only: the theme engine checks token names and values. The CSS is untrusted
/// like any other.
fn parse_custom_theme(value: &Json) -> Option<CustomTheme> {
    let id = text_of(value, "id").filter(|id| is_theme_id(id))?;
    let name = text_of(value, "name").map(trim).filter(|n| !n.is_empty())?;
    let tokens = value.get("tokens").and_then(Json::as_object);
    Some(CustomTheme {
        id: id.to_owned(),
        name: truncate_units(name, THEME_NAME_MAX).to_owned(),
        kind: match text_of(value, "kind") {
            Some("light") => ThemeKind::Light,
            _ => ThemeKind::Dark,
        },
        tokens: tokens
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
            .collect(),
        css: sanitize_user_css(text_of(value, "css").unwrap_or_default()).css,
    })
}

fn theme_to_json(theme: &CustomTheme) -> Json {
    let tokens = theme.tokens.iter();
    Json::object([
        ("id", Json::from(theme.id.as_str())),
        ("name", Json::from(theme.name.as_str())),
        ("kind", Json::from(theme.kind.name())),
        (
            "tokens",
            Json::object(tokens.map(|(k, v)| (k.as_str(), Json::from(v.as_str())))),
        ),
        ("css", Json::from(theme.css.as_str())),
    ])
}

fn plugins_to_json<'a>(plugins: impl Iterator<Item = (&'a String, &'a PluginEntry)>) -> Json {
    Json::object(plugins.map(|(id, entry)| {
        let settings = entry.settings.iter();
        let settings = Json::object(settings.map(|(k, v)| (k.as_str(), v.clone())));
        let mut fields = Vec::new();
        if let Some(enabled) = entry.enabled {
            fields.push(("enabled", Json::from(enabled)));
        }
        fields.push(("settings", settings));
        (id.as_str(), Json::object(fields))
    }))
}

/// The private half, as the encrypted store holds it while the config files hold the rest: the
/// connection, and each plugin's own settings.
pub(crate) fn private_to_json(settings: &Settings) -> Json {
    let kept = settings
        .plugins
        .iter()
        .filter(|(_, p)| !p.settings.is_empty());
    let kept: Vec<(&String, PluginEntry)> = kept
        .map(|(id, p)| {
            let entry = PluginEntry {
                enabled: None,
                settings: p.settings.clone(),
            };
            (id, entry)
        })
        .collect();
    Json::object([
        ("connection", settings.connection.to_json()),
        (
            "plugins",
            plugins_to_json(kept.iter().map(|(id, p)| (*id, p))),
        ),
    ])
}

/// Which backend kinds this build has.
pub type KnownBackend = Rc<dyn Fn(&str) -> bool>;

/// The record `snowdrop.settings`.
#[derive(Clone)]
pub struct SettingsSchema {
    known: KnownBackend,
}

impl SettingsSchema {
    /// A stored backend kind that `known` refuses reads as none chosen.
    pub fn new(known: KnownBackend) -> Self {
        Self { known }
    }

    /// Reads settings, however much of them is there and whatever else is.
    pub fn read(&self, data: &Json) -> Settings {
        let part = |key: &str| data.get(key).unwrap_or(&Json::Null);
        let custom_themes: Vec<CustomTheme> = part("customThemes")
            .as_array()
            .unwrap_or_default()
            .iter()
            .filter_map(parse_custom_theme)
            .collect();
        let mut appearance = Appearance::parse(part("appearance"));
        // A theme that is not there is the default, so that the picker shows it as selected.
        let stored = text_of(part("appearance"), "themeId").unwrap_or(DEFAULT_THEME_ID);
        let exists = builtin_themes().iter().any(|t| t.id == stored)
            || custom_themes.iter().any(|t| t.id == stored);
        if exists { stored } else { DEFAULT_THEME_ID }.clone_into(&mut appearance.theme_id);
        Settings {
            appearance,
            notifications: Notifications::parse(part("notifications")),
            behaviour: Behaviour::parse(part("behaviour")),
            connection: Connection::parse(part("connection"), &*self.known),
            keybinds: parse_keybinds(part("keybinds")),
            plugins: parse_plugins(part("plugins")),
            custom_css: sanitize_user_css(part("customCss").as_str().unwrap_or_default()).css,
            custom_themes,
        }
    }
}

impl Default for SettingsSchema {
    /// Any well-formed backend kind is kept.
    fn default() -> Self {
        Self::new(Rc::new(|_| true))
    }
}

impl fmt::Debug for SettingsSchema {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SettingsSchema")
    }
}

type Object = IndexMap<String, Json>;

fn object_at<'a>(data: &'a mut Object, key: &str) -> Option<&'a mut Object> {
    match data.get_mut(key) {
        Some(Json::Object(object)) => Some(object),
        _ => None,
    }
}

/// The object at `key`, or an empty one put there.
fn object_or_new<'a>(data: &'a mut Object, key: &str) -> Option<&'a mut Object> {
    if object_at(data, key).is_none() {
        data.insert(key.to_owned(), Json::Object(Object::new()));
    }
    object_at(data, key)
}

fn upgrade(to: u32, data: &mut Object) {
    match to {
        // `connection.account` arrives; the untouched old default URL moves to the proxy path.
        2 => {
            if let Some(connection) = object_at(data, "connection") {
                connection.insert("account".to_owned(), Json::Null);
                if let Some(Json::String(url)) = connection.get_mut("daemonUrl")
                    && url == LEGACY_DAEMON_URL
                {
                    DEFAULT_DAEMON_URL.clone_into(url);
                }
            }
        }
        // QuickCSS became Custom CSS, and the Silent Typing plugin a privacy switch.
        3 => {
            if let Some(css) = data.shift_remove("quickCss") {
                data.insert("customCss".to_owned(), css);
            }
            let silent = object_at(data, "plugins").and_then(|plugins| {
                plugins.get("silent-typing")?.as_object()?;
                plugins.shift_remove("silent-typing")
            });
            let enabled = silent.and_then(|s| s.get("enabled").and_then(Json::as_bool));
            if enabled == Some(true)
                && let Some(behaviour) = object_or_new(data, "behaviour")
            {
                behaviour.insert("sendTypingIndicators".to_owned(), Json::from(false));
            }
        }
        // Link previews are on by default now; a stored off was only ever the old default.
        4 => {
            if let Some(behaviour) = object_or_new(data, "behaviour") {
                behaviour.insert("linkPreviews".to_owned(), Json::from(true));
            }
        }
        // A percentage text scale became a size in pixels.
        5 => {
            if let Some(appearance) = object_at(data, "appearance") {
                let scale = appearance.shift_remove("fontScale");
                let scale = scale.and_then(|s| s.as_f64()).filter(|s| s.is_finite());
                let size = (15.0 * scale.unwrap_or(1.0)).round().clamp(12.0, 20.0);
                appearance.insert("fontSize".to_owned(), Json::from(size));
            }
        }
        _ => {}
    }
}

impl Schema for SettingsSchema {
    type Data = Settings;

    fn key(&self) -> &'static str {
        "snowdrop.settings"
    }

    fn version(&self) -> u32 {
        5
    }

    fn defaults(&self) -> Settings {
        Settings::default()
    }

    fn migrate(&self, to: u32, mut data: Json) -> Json {
        if let Json::Object(object) = &mut data {
            upgrade(to, object);
        }
        data
    }

    fn parse(&self, data: Json) -> Option<Settings> {
        Some(self.read(&data))
    }

    fn write(&self, s: &Settings) -> Json {
        Json::object([
            ("appearance", s.appearance.to_json()),
            ("notifications", s.notifications.to_json()),
            ("behaviour", s.behaviour.to_json()),
            ("connection", s.connection.to_json()),
            ("keybinds", strings_to_json(&s.keybinds)),
            ("plugins", plugins_to_json(s.plugins.iter())),
            ("customCss", Json::from(s.custom_css.as_str())),
            (
                "customThemes",
                Json::array(s.custom_themes.iter().map(theme_to_json)),
            ),
        ])
    }
}
