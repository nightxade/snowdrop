//! Which tier each setting lives in (docs/agents/ENCRYPTION.md, "Two tiers").
//!
//! - config: plain files under `$XDG_CONFIG_HOME/snowdrop/`, watched, so that dotfiles and
//!   theming tools can set the look. Only for a value that cannot name or reveal a person, a chat
//!   or a message.
//! - private: the encrypted store.
//!
//! Unknown means private.

use std::fmt;

use indexmap::IndexMap;
use snowdrop_theme::custom::CustomTheme;
use snowdrop_theme::zoom::{Direction, step_zoom, zoom_percent};

use super::settings::{
    Appearance, Behaviour, Connection, Notifications, PluginEntry, Settings, SettingsSchema,
    private_to_json,
};
use super::ui::Ui;
use crate::records::{Json, Schema};
use crate::store::Store;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Config,
    Private,
}

/// What a value is, by its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Boolean,
    Enum,
    Number,
    HexColour,
    ThemeId,
    Css,
    KeybindMap,
    ThemeSet,
    Text,
    Account,
    Url,
    Path,
    PluginSettings,
    IdMap,
}

impl Shape {
    /// Whether it could hold a chat id, a number, a UUID or message text. A theme id names a
    /// theme the app has; CSS is the user's own, sanitised; keybinds are command ids and chords.
    pub fn can_hold_identifying_data(self) -> bool {
        matches!(
            self,
            Self::Text
                | Self::Account
                | Self::Url
                | Self::Path
                | Self::PluginSettings
                | Self::IdMap
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TierEntry {
    /// Dotted path in the settings record; `*` stands for a key that is data (a plugin id).
    pub path: &'static str,
    pub tier: Tier,
    pub shape: Shape,
    pub reason: &'static str,
}

const fn config(path: &'static str, shape: Shape, reason: &'static str) -> TierEntry {
    TierEntry {
        path,
        tier: Tier::Config,
        shape,
        reason,
    }
}

const fn private(path: &'static str, shape: Shape, reason: &'static str) -> TierEntry {
    TierEntry {
        path,
        tier: Tier::Private,
        shape,
        reason,
    }
}

pub const SETTINGS_TIERS: &[TierEntry] = &[
    config(
        "appearance.themeId",
        Shape::ThemeId,
        "Names a built-in or file theme, a look and not a person.",
    ),
    config(
        "appearance.accent",
        Shape::HexColour,
        "A colour: six hex digits cannot hold a name or a message.",
    ),
    config(
        "appearance.shell",
        Shape::Enum,
        "Standard or boxed TUI layout, a fixed choice.",
    ),
    config(
        "appearance.fontSize",
        Shape::Number,
        "A clamped pixel size for message text.",
    ),
    config(
        "appearance.zoom",
        Shape::Number,
        "A clamped zoom factor for the whole window.",
    ),
    config(
        "appearance.saturation",
        Shape::Number,
        "A clamped colour saturation between 0 and 1.",
    ),
    config(
        "appearance.reducedMotion",
        Shape::Enum,
        "System, on or off: an accessibility choice only.",
    ),
    config(
        "appearance.showAvatars",
        Shape::Boolean,
        "A layout toggle for profile pictures, with no content of its own.",
    ),
    config(
        "appearance.clock24h",
        Shape::Boolean,
        "A time-format toggle.",
    ),
    config(
        "appearance.strongFocus",
        Shape::Boolean,
        "An accessibility toggle for the focus outline.",
    ),
    config(
        "appearance.largeTargets",
        Shape::Boolean,
        "An accessibility toggle for larger hit targets.",
    ),
    config(
        "appearance.splitHomeByType",
        Shape::Boolean,
        "A list-layout toggle for Home; names no chat.",
    ),
    config(
        "notifications.enabled",
        Shape::Boolean,
        "The global switch for desktop notifications.",
    ),
    config(
        "notifications.mode",
        Shape::Enum,
        "All, mentions or none, for every chat alike.",
    ),
    config(
        "notifications.sound",
        Shape::Boolean,
        "The global notification sound toggle.",
    ),
    config(
        "notifications.showPreview",
        Shape::Boolean,
        "Whether a notification shows the message text; the setting holds no text.",
    ),
    config(
        "behaviour.enterToSend",
        Shape::Boolean,
        "Keyboard behaviour of the composer.",
    ),
    config(
        "behaviour.sendTypingIndicators",
        Shape::Boolean,
        "Whether typing indicators are sent; the value is only on or off.",
    ),
    config(
        "behaviour.sendReadReceipts",
        Shape::Boolean,
        "Whether read receipts are sent; the value is only on or off.",
    ),
    config(
        "behaviour.showReadReceipts",
        Shape::Boolean,
        "A display switch for delivery marks.",
    ),
    config(
        "behaviour.markdown",
        Shape::Boolean,
        "Whether markdown becomes native formatting on send.",
    ),
    config(
        "behaviour.linkPreviews",
        Shape::Boolean,
        "The link-preview switch.",
    ),
    config(
        "behaviour.focusComposerOnOpen",
        Shape::Boolean,
        "Where keyboard focus lands on opening a chat.",
    ),
    config(
        "behaviour.verboseLogging",
        Shape::Boolean,
        "The log-level switch.",
    ),
    config(
        "behaviour.closeToTray",
        Shape::Boolean,
        "Whether closing the window keeps running in the tray.",
    ),
    private(
        "connection.backend",
        Shape::Enum,
        "Picks the account scope the private stores live under; not worth splitting from its group.",
    ),
    private(
        "connection.daemonUrl",
        Shape::Url,
        "A URL: free text that can carry a host, credentials or an account in its path.",
    ),
    private(
        "connection.account",
        Shape::Account,
        "The signal-cli account: a phone number or an ACI.",
    ),
    private(
        "connection.mockLiveliness",
        Shape::Boolean,
        "Demo-only toggle; stays with the connection group it belongs to.",
    ),
    private(
        "connection.desktop.mode",
        Shape::Enum,
        "Spawn or external; decides which program runs, so an outside file may not set it.",
    ),
    private(
        "connection.desktop.binaryPath",
        Shape::Path,
        "A path to a program Snowdrop will run: never settable from a plain file.",
    ),
    private(
        "connection.desktop.account",
        Shape::Account,
        "The account number given to signal-cli with -a.",
    ),
    private(
        "connection.desktop.externalUrl",
        Shape::Url,
        "The URL of the daemon Snowdrop talks to; free text.",
    ),
    config(
        "keybinds",
        Shape::KeybindMap,
        "Command ids (fixed by the app) mapped to key chords.",
    ),
    config(
        "plugins.*.enabled",
        Shape::Boolean,
        "A plugin id (fixed by the installed plugins) and an on/off flag.",
    ),
    private(
        "plugins.*.settings",
        Shape::PluginSettings,
        "A plugin’s own free-form values: Keyword Alerts holds the words you watch for, another could hold a contact.",
    ),
    config(
        "customCss",
        Shape::Css,
        "The user’s own stylesheet, passed through the sanitiser (no remote imports or urls).",
    ),
    config(
        "customThemes",
        Shape::ThemeSet,
        "Imported themes: a name, a kind, colour tokens and sanitised CSS.",
    ),
];

/// The tier of a settings path; one not listed is private.
pub fn tier_of(path: &str) -> Tier {
    let plugin = path
        .strip_prefix("plugins.")
        .and_then(|rest| rest.split_once('.'))
        .filter(|(id, _)| !id.is_empty() && !id.contains('*'));
    let normal = plugin.map(|(_, field)| format!("plugins.*.{field}"));
    let path = normal.as_deref().unwrap_or(path);
    SETTINGS_TIERS
        .iter()
        .find(|e| e.path == path)
        .map_or(Tier::Private, |e| e.tier)
}

/// What `config.json`, `custom.css` and `themes/` hold.
#[derive(Clone, PartialEq)]
pub struct ConfigData {
    pub appearance: Appearance,
    pub notifications: Notifications,
    pub behaviour: Behaviour,
    pub keybinds: IndexMap<String, String>,
    /// The plugins the user has toggled.
    pub plugin_enabled: IndexMap<String, bool>,
    pub custom_css: String,
    pub custom_themes: Vec<CustomTheme>,
}

/// What stays in the encrypted store.
#[derive(Clone, PartialEq)]
pub struct PrivateData {
    pub connection: Connection,
    pub plugin_settings: IndexMap<String, IndexMap<String, Json>>,
}

impl fmt::Debug for ConfigData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfigData").finish_non_exhaustive()
    }
}

impl fmt::Debug for PrivateData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PrivateData").finish_non_exhaustive()
    }
}

pub fn split(s: Settings) -> (ConfigData, PrivateData) {
    let mut plugin_enabled = IndexMap::new();
    let mut plugin_settings = IndexMap::new();
    for (id, entry) in s.plugins {
        if let Some(enabled) = entry.enabled {
            plugin_enabled.insert(id.clone(), enabled);
        }
        plugin_settings.insert(id, entry.settings);
    }
    let config = ConfigData {
        appearance: s.appearance,
        notifications: s.notifications,
        behaviour: s.behaviour,
        keybinds: s.keybinds,
        plugin_enabled,
        custom_css: s.custom_css,
        custom_themes: s.custom_themes,
    };
    let private = PrivateData {
        connection: s.connection,
        plugin_settings,
    };
    (config, private)
}

pub fn merge(config: ConfigData, mut private: PrivateData) -> Settings {
    let mut plugins = IndexMap::new();
    for (id, enabled) in config.plugin_enabled {
        let settings = private.plugin_settings.shift_remove(&id);
        let entry = PluginEntry {
            enabled: Some(enabled),
            settings: settings.unwrap_or_default(),
        };
        plugins.insert(id, entry);
    }
    for (id, settings) in private.plugin_settings {
        let entry = PluginEntry {
            enabled: None,
            settings,
        };
        plugins.insert(id, entry);
    }
    Settings {
        appearance: config.appearance,
        notifications: config.notifications,
        behaviour: config.behaviour,
        connection: private.connection,
        keybinds: config.keybinds,
        plugins,
        custom_css: config.custom_css,
        custom_themes: config.custom_themes,
    }
}

/// The record `snowdrop.settings` while the config files hold their half: it is read like the
/// whole one (what is absent takes its default, and the files then overlay it), and only the
/// private half is written.
#[derive(Clone, Debug, Default)]
pub struct PrivateSettingsSchema(pub SettingsSchema);

impl Schema for PrivateSettingsSchema {
    type Data = Settings;

    fn key(&self) -> &str {
        self.0.key()
    }

    fn version(&self) -> u32 {
        self.0.version()
    }

    fn defaults(&self) -> Settings {
        self.0.defaults()
    }

    fn migrate(&self, to: u32, data: Json) -> Json {
        self.0.migrate(to, data)
    }

    fn parse(&self, data: Json) -> Option<Settings> {
        self.0.parse(data)
    }

    fn write(&self, settings: &Settings) -> Json {
        private_to_json(settings)
    }
}

/// Moves the zoom one step, or with `None` back to 100%, and flashes the level. Keys, the command
/// palette and Ctrl+wheel all go through here.
pub fn step_zoom_setting(settings: &Store<Settings>, ui: &Store<Ui>, direction: Option<Direction>) {
    let current = settings.get().appearance.zoom;
    let next = direction.map_or(1.0, |d| step_zoom(current, d));
    settings.update(|s| s.appearance.zoom = next);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole percentage from 67 to 200"
    )]
    let percent = zoom_percent(next) as u32;
    ui.update(|ui| ui.show_zoom_notice(percent));
}
