//! The settings: their pages, and everything on them a search finds.

use Group::{Customise, General, System, You};

/// Pages that belong together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    You,
    General,
    Customise,
    System,
    FromPlugins,
}

impl Group {
    pub const ALL: [Self; 5] = [You, General, Customise, System, Self::FromPlugins];

    pub const fn title(self) -> &'static str {
        match self {
            You => "You",
            General => "General",
            Customise => "Customise",
            System => "System",
            Self::FromPlugins => "From plugins",
        }
    }
}

macro_rules! pages {
    ($($(#[$note:meta])* $page:ident = $name:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum Page {
            $($(#[$note])* $page,)*
        }

        impl Page {
            pub const ALL: &[Self] = &[$(Self::$page),*];

            /// What a link to it says.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$page => $name),*
                }
            }
        }
    };
}

pages! {
    Profile = "profile",
    Privacy = "privacy",
    #[default]
    Appearance = "appearance",
    Accessibility = "accessibility",
    Notifications = "notifications",
    Keybinds = "keybinds",
    Behaviour = "behaviour",
    CustomEmoji = "custom-emoji",
    Plugins = "plugins",
    Themes = "themes",
    CustomCss = "custom-css",
    Connection = "connection",
    Data = "data",
    About = "about",
    VimKeys = "vim-keys",
}

impl Page {
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|page| page.name() == name).copied()
    }

    /// The plugin it comes from, and goes with.
    pub const fn plugin(self) -> Option<&'static str> {
        match self {
            Self::VimKeys => Some("vim-mode"),
            _ => None,
        }
    }

    pub fn info(self) -> &'static PageInfo {
        // Every page is in the list, in this order; a test looks.
        &PAGES[self as usize]
    }
}

/// Something on a page that a search finds by itself. What shows it has the same id.
#[derive(Debug)]
pub struct Entry {
    pub id: &'static str,
    pub label: &'static str,
    /// Only for the search: what is on the page can say more.
    pub about: &'static str,
    pub keywords: &'static [&'static str],
}

#[derive(Debug)]
pub struct PageInfo {
    pub id: Page,
    pub group: Group,
    pub title: &'static str,
    pub description: &'static str,
    pub keywords: &'static [&'static str],
    pub entries: &'static [Entry],
}

/// The name of what is on some page.
pub fn label_of(entry: &str) -> Option<&'static str> {
    let mut entries = PAGES.iter().flat_map(|page| page.entries);
    entries.find(|one| one.id == entry).map(|one| one.label)
}

static PAGES: [PageInfo; Page::ALL.len()] = [
    PageInfo {
        id: Page::Profile,
        group: You,
        title: "My profile",
        description: "How you appear to others. Your profile is managed in the Signal app on your phone.",
        keywords: &["account", "name", "avatar", "number"],
        entries: &[
            Entry {
                id: "profile.card",
                label: "Profile",
                about: "",
                keywords: &["name", "about", "avatar"],
            },
            Entry {
                id: "profile.account",
                label: "Account ID",
                about: "",
                keywords: &["aci", "number", "copy"],
            },
        ],
    },
    PageInfo {
        id: Page::Privacy,
        group: You,
        title: "Privacy & security",
        description: "What others can learn from you, what Snowdrop keeps on this device, and (desktop) its encryption.",
        keywords: &["security", "tracking", "encryption"],
        entries: &[
            Entry {
                id: "privacy.encryptionStatus",
                label: "Encrypted on this computer",
                about: "",
                keywords: &["encryption", "keyring", "vault", "status"],
            },
            Entry {
                id: "privacy.recoveryKey",
                label: "Recovery key",
                about: "",
                keywords: &["recovery", "backup code"],
            },
            Entry {
                id: "privacy.removeRecoveryKey",
                label: "Remove recovery key",
                about: "",
                keywords: &["recovery"],
            },
            Entry {
                id: "privacy.passphrase",
                label: "Passphrase",
                about: "",
                keywords: &["password", "unlock"],
            },
            Entry {
                id: "privacy.keyring",
                label: "Re-save key to this keyring",
                about: "",
                keywords: &[
                    "keyring",
                    "kwallet",
                    "gnome keyring",
                    "keepassxc",
                    "keychain",
                ],
            },
            Entry {
                id: "privacy.eraseAll",
                label: "Erase all local data",
                about: "",
                keywords: &["erase", "wipe", "delete", "reset"],
            },
            Entry {
                id: "privacy.receipts",
                label: "Send read receipts",
                about: "Tell people when you’ve read their messages.",
                keywords: &[],
            },
            Entry {
                id: "privacy.showReceipts",
                label: "Show read receipts on your messages",
                about: "The delivered/read mark after your own messages.",
                keywords: &["read receipts", "delivered", "seen", "ticks"],
            },
            Entry {
                id: "privacy.typing",
                label: "Send typing indicators",
                about: "Show people when you’re writing to them.",
                keywords: &["silent", "typing"],
            },
            Entry {
                id: "privacy.blocked",
                label: "Blocked people and groups",
                about: "See who you blocked, and unblock them.",
                keywords: &["block", "unblock", "blocked contacts"],
            },
            Entry {
                id: "privacy.clearUrls",
                label: "Strip tracking parameters from links",
                about: "Uses the Clear URLs plugin.",
                keywords: &["utm", "fbclid"],
            },
            Entry {
                id: "privacy.local",
                label: "What stays on this device",
                about: "",
                keywords: &["spaces", "notes", "history", "local"],
            },
        ],
    },
    PageInfo {
        id: Page::Appearance,
        group: General,
        title: "Appearance",
        description: "Theme, accent colour, profile pictures and text size. Changes apply as you make them.",
        keywords: &["look", "display"],
        entries: &[
            Entry {
                id: "appearance.theme",
                label: "Theme",
                about: "",
                keywords: &[
                    "dark",
                    "light",
                    "dark mode",
                    "light mode",
                    "dusk",
                    "midnight",
                    "linen",
                    "contrast",
                    "wallpaper",
                    "wallbash",
                    "pywal",
                ],
            },
            Entry {
                id: "appearance.accent",
                label: "Accent colour",
                about: "",
                keywords: &["color", "highlight"],
            },
            Entry {
                id: "appearance.shell",
                label: "Layout",
                about: "",
                keywords: &["tui", "terminal", "standard", "monospace", "borders"],
            },
            Entry {
                id: "appearance.preview",
                label: "Message preview",
                about: "",
                keywords: &["messages", "layout"],
            },
            Entry {
                id: "appearance.showAvatars",
                label: "Show profile pictures in chat",
                about: "",
                keywords: &["avatars", "icons", "photos"],
            },
            Entry {
                id: "appearance.splitHome",
                label: "Separate groups and direct messages",
                about: "",
                keywords: &["home", "sidebar", "dms", "groups", "split", "sections"],
            },
            Entry {
                id: "appearance.clock",
                label: "Time format",
                about: "",
                keywords: &["12", "24", "hour", "clock"],
            },
            Entry {
                id: "appearance.fontSize",
                label: "Font size",
                about: "",
                keywords: &[
                    "font",
                    "scale",
                    "text size",
                    "text",
                    "bigger",
                    "smaller",
                    "px",
                    "pixels",
                ],
            },
            Entry {
                id: "appearance.zoom",
                label: "Zoom",
                about: "",
                keywords: &[
                    "ui", "scale", "browser", "magnify", "bigger", "smaller", "percent",
                    "shortcut", "keys", "ctrl",
                ],
            },
        ],
    },
    PageInfo {
        id: Page::Accessibility,
        group: General,
        title: "Accessibility",
        description: "Motion, focus visibility, colour and target size.",
        keywords: &["a11y"],
        entries: &[
            Entry {
                id: "a11y.motion",
                label: "Reduce motion",
                about: "",
                keywords: &["animation"],
            },
            Entry {
                id: "a11y.focus",
                label: "High-contrast focus outline",
                about: "",
                keywords: &["keyboard", "ring"],
            },
            Entry {
                id: "a11y.targets",
                label: "Larger click targets",
                about: "",
                keywords: &["touch", "size"],
            },
            Entry {
                id: "a11y.saturation",
                label: "Saturation",
                about: "",
                keywords: &["colour", "color", "grayscale", "grey", "gray", "desaturate"],
            },
        ],
    },
    PageInfo {
        id: Page::Notifications,
        group: General,
        title: "Notifications",
        description: "Desktop notifications for new messages.",
        keywords: &["alerts", "desktop"],
        entries: &[
            Entry {
                id: "notifications.permission",
                label: "Notification permission",
                about: "",
                keywords: &["allow", "test", "browser", "system"],
            },
            Entry {
                id: "notifications.enabled",
                label: "Desktop notifications",
                about: "",
                keywords: &[],
            },
            Entry {
                id: "notifications.mode",
                label: "Notify me about",
                about: "",
                keywords: &["mentions", "all"],
            },
            Entry {
                id: "notifications.preview",
                label: "Show message text",
                about: "",
                keywords: &["preview", "privacy"],
            },
            Entry {
                id: "notifications.mute",
                label: "Muting spaces and conversations",
                about: "",
                keywords: &["mute", "space", "override"],
            },
            Entry {
                id: "notifications.sound",
                label: "Sounds",
                about: "",
                keywords: &[],
            },
        ],
    },
    PageInfo {
        id: Page::Keybinds,
        group: General,
        title: "Keybinds",
        description: "Every command and its shortcut, including ones that have none yet.",
        keywords: &["keyboard", "shortcuts", "hotkeys"],
        entries: &[Entry {
            id: "keybinds.list",
            label: "Shortcuts",
            about: "",
            keywords: &[],
        }],
    },
    PageInfo {
        id: Page::Behaviour,
        group: General,
        title: "Behaviour",
        description: "How the composer and messages behave.",
        keywords: &["behavior", "composer", "chat"],
        entries: &[
            Entry {
                id: "behaviour.enter",
                label: "Send with",
                about: "",
                keywords: &["enter", "shift", "newline"],
            },
            Entry {
                id: "behaviour.focusComposerOnOpen",
                label: "Focus the message box when opening a conversation",
                about: "",
                keywords: &["composer", "cursor", "focus", "vim"],
            },
            Entry {
                id: "behaviour.markdown",
                label: "Markdown formatting",
                about: "",
                keywords: &["bold", "italic"],
            },
            Entry {
                id: "behaviour.linkPreviews",
                label: "Link previews",
                about: "",
                keywords: &["preview", "url", "link", "embed"],
            },
            Entry {
                id: "behaviour.closeToTray",
                label: "Keep running in the tray when the window is closed",
                about: "",
                keywords: &[
                    "tray",
                    "close",
                    "quit",
                    "background",
                    "minimise",
                    "minimize",
                ],
            },
        ],
    },
    PageInfo {
        id: Page::CustomEmoji,
        group: Customise,
        title: "Custom emoji",
        description: "Your own emoji: images, or text like ¯\\_(ツ)_/¯. Type :name: to use one, in any chat.",
        keywords: &["emoji", "sticker", "image", "picker"],
        entries: &[
            Entry {
                id: "customEmoji.kind",
                label: "Kind",
                about: "",
                keywords: &["add", "new", "image", "text"],
            },
            Entry {
                id: "customEmoji.name",
                label: "Name",
                about: "",
                keywords: &["add", "new", "emoji name"],
            },
            Entry {
                id: "customEmoji.upload",
                label: "Image",
                about: "",
                keywords: &["add", "new", "upload", "png", "gif", "file"],
            },
            Entry {
                id: "customEmoji.text",
                label: "Text",
                about: "",
                keywords: &["add", "new", "kaomoji"],
            },
            Entry {
                id: "customEmoji.collection",
                label: "Your collection",
                about: "",
                keywords: &["remove", "manage"],
            },
        ],
    },
    PageInfo {
        id: Page::Plugins,
        group: Customise,
        title: "Plugins",
        description: "Turn features on and off. Everything applies immediately, no restart.",
        keywords: &["extensions", "addons"],
        entries: &[Entry {
            id: "plugins.grid",
            label: "Plugins",
            about: "",
            keywords: &[],
        }],
    },
    PageInfo {
        id: Page::Themes,
        group: Customise,
        title: "Themes",
        description: "Built-in themes, plus your own as JSON files.",
        keywords: &["colours", "import", "export"],
        entries: &[
            Entry {
                id: "themes.builtin",
                label: "Themes",
                about: "",
                keywords: &["dusk", "midnight", "linen"],
            },
            Entry {
                id: "themes.import",
                label: "Import a theme",
                about: "",
                keywords: &["json", "file", "export"],
            },
        ],
    },
    PageInfo {
        id: Page::CustomCss,
        group: Customise,
        title: "Custom CSS",
        description: "Your own CSS, applied live on top of the theme.",
        keywords: &["quickcss", "style", "stylesheet", "safe mode"],
        entries: &[
            Entry {
                id: "custom-css.editor",
                label: "Editor",
                about: "",
                keywords: &[],
            },
            Entry {
                id: "custom-css.hooks",
                label: "Styling hooks",
                about: "",
                keywords: &["data-snowdrop", "selectors", "tokens"],
            },
        ],
    },
    PageInfo {
        id: Page::Connection,
        group: System,
        title: "Connection",
        description: "Where Snowdrop gets your messages from.",
        keywords: &["signal-cli", "daemon", "demo", "backend", "server"],
        entries: &[
            Entry {
                id: "connection.backend",
                label: "Source",
                about: "",
                keywords: &["demo", "signal-cli"],
            },
            Entry {
                id: "connection.desktopMode",
                label: "Run signal-cli",
                about: "",
                keywords: &["desktop", "bundled", "external", "daemon"],
            },
            Entry {
                id: "connection.program",
                label: "signal-cli program",
                about: "",
                keywords: &["path", "bundled", "install", "binary"],
            },
            Entry {
                id: "connection.url",
                label: "Daemon address",
                about: "",
                keywords: &["url", "proxy"],
            },
            Entry {
                id: "connection.account",
                label: "Account",
                about: "",
                keywords: &["number", "phone"],
            },
            Entry {
                id: "connection.installedSignalCli",
                label: "Installed signal-cli",
                about: "",
                keywords: &["download", "version", "github", "update"],
            },
            Entry {
                id: "connection.test",
                label: "Test connection",
                about: "",
                keywords: &[],
            },
            Entry {
                id: "connection.syncContactsAndGroups",
                label: "Sync contacts and groups",
                about: "",
                keywords: &["resend", "phone", "block list", "linking"],
            },
            Entry {
                id: "connection.liveliness",
                label: "Simulated activity",
                about: "",
                keywords: &["demo"],
            },
            Entry {
                id: "connection.signOut",
                label: "Sign out",
                about: "",
                keywords: &["leave demo", "disconnect", "log out", "unlink"],
            },
        ],
    },
    PageInfo {
        id: Page::Data,
        group: System,
        title: "Data & storage",
        description: "Your message history is stored only on this device. Export it or clear it here.",
        keywords: &["history", "backup", "storage"],
        entries: &[
            Entry {
                id: "data.usage",
                label: "Storage used",
                about: "",
                keywords: &["quota", "size"],
            },
            Entry {
                id: "data.sentPhotos",
                label: "Full-quality sent photos",
                about: "",
                keywords: &[
                    "originals",
                    "images",
                    "pictures",
                    "size",
                    "space",
                    "storage",
                ],
            },
            Entry {
                id: "data.freeUp",
                label: "Free up space",
                about: "",
                keywords: &[
                    "originals",
                    "photos",
                    "images",
                    "remove",
                    "delete",
                    "clean",
                    "quality",
                    "disk",
                ],
            },
            Entry {
                id: "data.export",
                label: "Export history",
                about: "",
                keywords: &["download", "json", "backup"],
            },
            Entry {
                id: "data.historyImport",
                label: "Message history import",
                about: "",
                keywords: &["archive", "transfer", "search", "phone", "progress"],
            },
            Entry {
                id: "data.diagnosticsVerbose",
                label: "Verbose logging",
                about: "",
                keywords: &["debug", "log", "diagnostics", "troubleshoot"],
            },
            Entry {
                id: "data.diagnosticsCopyLog",
                label: "Copy recent log",
                about: "",
                keywords: &["log", "diagnostics", "copy", "debug", "support"],
            },
            Entry {
                id: "data.diagnosticsOpenFolder",
                label: "Open log folder",
                about: "",
                keywords: &["log", "diagnostics", "folder", "file manager"],
            },
            Entry {
                id: "data.clear",
                label: "Clear history",
                about: "",
                keywords: &["delete", "wipe"],
            },
            Entry {
                id: "data.reset",
                label: "Reset all settings",
                about: "",
                keywords: &["defaults"],
            },
        ],
    },
    PageInfo {
        id: Page::About,
        group: System,
        title: "About",
        description: "Version, licences and the fine print.",
        keywords: &["licenses", "licences", "version", "legal", "credits"],
        entries: &[
            Entry {
                id: "about.version",
                label: "Version",
                about: "",
                keywords: &[],
            },
            Entry {
                id: "about.licences",
                label: "Open-source licences",
                about: "",
                keywords: &["mit", "dependencies"],
            },
            Entry {
                id: "about.themeCredits",
                label: "Colour theme palettes",
                about: "",
                keywords: &[
                    "credits",
                    "licence",
                    "license",
                    "catppuccin",
                    "rose pine",
                    "gruvbox",
                    "nord",
                ],
            },
            Entry {
                id: "about.signalCli",
                label: "signal-cli",
                about: "",
                keywords: &["gpl", "source", "licence", "license", "bundled"],
            },
            Entry {
                id: "about.legal",
                label: "Legal",
                about: "",
                keywords: &["trademark", "signal"],
            },
        ],
    },
    PageInfo {
        id: Page::VimKeys,
        group: Group::FromPlugins,
        title: "Vim keys",
        description: "Added by the Vim mode plugin.",
        keywords: &[],
        entries: &[],
    },
];
