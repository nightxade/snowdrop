//! Credit for the palettes the built-in colour themes are ported from. The copyright lines are
//! copied from each project's own licence file as fetched on 2026-12-09; `THIRD_PARTY_NOTICES.md`
//! carries the same entries and the About page lists them.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeCredit {
    /// The family name of the theme picker and [`crate::Theme::family`].
    pub family: &'static str,
    pub licence: &'static str,
    /// Exactly as published, or `None` when the project publishes none.
    pub copyright: Option<&'static str>,
    /// Where the colour values were read.
    pub sources: &'static [&'static str],
    /// The licence text (for Gruvbox, the README that states it).
    pub licence_url: &'static str,
}

pub const THEME_CREDITS: &[ThemeCredit] = &[
    ThemeCredit {
        family: "Rosé Pine",
        licence: "MIT",
        copyright: Some("Copyright (c) 2023 Rosé Pine"),
        sources: &[
            "https://raw.githubusercontent.com/rose-pine/neovim/main/lua/rose-pine/palette.lua",
        ],
        licence_url: "https://raw.githubusercontent.com/rose-pine/neovim/main/LICENSE",
    },
    ThemeCredit {
        family: "Catppuccin",
        licence: "MIT",
        copyright: Some("Copyright (c) 2021 Catppuccin"),
        sources: &[
            "https://raw.githubusercontent.com/catppuccin/palette/main/palette.json",
            "https://raw.githubusercontent.com/catppuccin/nvim/main/lua/catppuccin/palettes/macchiato.lua",
            "https://raw.githubusercontent.com/catppuccin/nvim/main/lua/catppuccin/palettes/mocha.lua",
        ],
        licence_url: "https://raw.githubusercontent.com/catppuccin/palette/main/LICENSE",
    },
    ThemeCredit {
        family: "Gruvbox",
        licence: "MIT/X11",
        copyright: None,
        sources: &["https://raw.githubusercontent.com/morhetz/gruvbox/master/colors/gruvbox.vim"],
        licence_url: "https://raw.githubusercontent.com/morhetz/gruvbox/master/README.md",
    },
    ThemeCredit {
        family: "Nord",
        licence: "MIT",
        copyright: Some(
            "Copyright (c) 2016-present Sven Greb <development@svengreb.de> (https://www.svengreb.de)",
        ),
        sources: &["https://www.nordtheme.com/docs/colors-and-palettes"],
        licence_url: "https://raw.githubusercontent.com/nordtheme/nord/develop/license",
    },
    ThemeCredit {
        family: "Everforest",
        licence: "MIT",
        copyright: Some("Copyright (c) 2019 sainnhe"),
        sources: &[
            "https://raw.githubusercontent.com/sainnhe/everforest/master/autoload/everforest.vim",
        ],
        licence_url: "https://raw.githubusercontent.com/sainnhe/everforest/master/LICENSE",
    },
    ThemeCredit {
        family: "Tokyo Night",
        licence: "Apache-2.0",
        copyright: None,
        sources: &[
            "https://raw.githubusercontent.com/folke/tokyonight.nvim/main/lua/tokyonight/colors/storm.lua",
            "https://raw.githubusercontent.com/folke/tokyonight.nvim/main/lua/tokyonight/colors/night.lua",
            "https://raw.githubusercontent.com/folke/tokyonight.nvim/main/extras/kitty/tokyonight_day.conf",
        ],
        licence_url: "https://raw.githubusercontent.com/folke/tokyonight.nvim/main/LICENSE",
    },
    ThemeCredit {
        family: "Dracula",
        licence: "MIT",
        copyright: Some("Copyright (c) 2023 Dracula Theme"),
        sources: &["https://spec.draculatheme.com/"],
        licence_url: "https://raw.githubusercontent.com/dracula/dracula-theme/master/LICENSE",
    },
    ThemeCredit {
        family: "Kanagawa",
        licence: "MIT",
        copyright: Some("Copyright (c) 2021 Tommaso Laurenzi"),
        sources: &[
            "https://raw.githubusercontent.com/rebelot/kanagawa.nvim/master/lua/kanagawa/colors.lua",
            "https://raw.githubusercontent.com/rebelot/kanagawa.nvim/master/lua/kanagawa/themes.lua",
        ],
        licence_url: "https://raw.githubusercontent.com/rebelot/kanagawa.nvim/master/LICENSE",
    },
];
