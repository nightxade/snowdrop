/**
 * Credit for the palettes the built-in colour themes are ported from. The lines below are copied from
 * each project's own licence file as fetched on 2026-12-09; THIRD_PARTY_NOTICES.md carries the same
 * entries (a test keeps the two in step) and the About page lists them.
 */
export interface ThemeCredit {
  /** The family name used by the theme picker and `Theme.family`. */
  family: string;
  /** SPDX-style licence name. */
  licence: string;
  /** The copyright line exactly as published, or null when the project publishes none. */
  copyright: string | null;
  /** Where the colour values were read. */
  sources: readonly string[];
  /** The licence text (or, for Gruvbox, the README that states it). */
  licenceUrl: string;
}

export const THEME_CREDITS: readonly ThemeCredit[] = [
  {
    family: 'Rosé Pine',
    licence: 'MIT',
    copyright: 'Copyright (c) 2023 Rosé Pine',
    sources: ['https://raw.githubusercontent.com/rose-pine/neovim/main/lua/rose-pine/palette.lua'],
    licenceUrl: 'https://raw.githubusercontent.com/rose-pine/neovim/main/LICENSE',
  },
  {
    family: 'Catppuccin',
    licence: 'MIT',
    copyright: 'Copyright (c) 2021 Catppuccin',
    sources: [
      'https://raw.githubusercontent.com/catppuccin/palette/main/palette.json',
      'https://raw.githubusercontent.com/catppuccin/nvim/main/lua/catppuccin/palettes/macchiato.lua',
      'https://raw.githubusercontent.com/catppuccin/nvim/main/lua/catppuccin/palettes/mocha.lua',
    ],
    licenceUrl: 'https://raw.githubusercontent.com/catppuccin/palette/main/LICENSE',
  },
  {
    family: 'Gruvbox',
    licence: 'MIT/X11',
    copyright: null,
    sources: ['https://raw.githubusercontent.com/morhetz/gruvbox/master/colors/gruvbox.vim'],
    licenceUrl: 'https://raw.githubusercontent.com/morhetz/gruvbox/master/README.md',
  },
  {
    family: 'Nord',
    licence: 'MIT',
    copyright:
      'Copyright (c) 2016-present Sven Greb <development@svengreb.de> (https://www.svengreb.de)',
    sources: ['https://www.nordtheme.com/docs/colors-and-palettes'],
    licenceUrl: 'https://raw.githubusercontent.com/nordtheme/nord/develop/license',
  },
  {
    family: 'Everforest',
    licence: 'MIT',
    copyright: 'Copyright (c) 2019 sainnhe',
    sources: [
      'https://raw.githubusercontent.com/sainnhe/everforest/master/autoload/everforest.vim',
    ],
    licenceUrl: 'https://raw.githubusercontent.com/sainnhe/everforest/master/LICENSE',
  },
  {
    family: 'Tokyo Night',
    licence: 'Apache-2.0',
    copyright: null,
    sources: [
      'https://raw.githubusercontent.com/folke/tokyonight.nvim/main/lua/tokyonight/colors/storm.lua',
      'https://raw.githubusercontent.com/folke/tokyonight.nvim/main/lua/tokyonight/colors/night.lua',
      'https://raw.githubusercontent.com/folke/tokyonight.nvim/main/extras/kitty/tokyonight_day.conf',
    ],
    licenceUrl: 'https://raw.githubusercontent.com/folke/tokyonight.nvim/main/LICENSE',
  },
  {
    family: 'Dracula',
    licence: 'MIT',
    copyright: 'Copyright (c) 2023 Dracula Theme',
    sources: ['https://spec.draculatheme.com/'],
    licenceUrl: 'https://raw.githubusercontent.com/dracula/dracula-theme/master/LICENSE',
  },
  {
    family: 'Kanagawa',
    licence: 'MIT',
    copyright: 'Copyright (c) 2021 Tommaso Laurenzi',
    sources: [
      'https://raw.githubusercontent.com/rebelot/kanagawa.nvim/master/lua/kanagawa/colors.lua',
      'https://raw.githubusercontent.com/rebelot/kanagawa.nvim/master/lua/kanagawa/themes.lua',
    ],
    licenceUrl: 'https://raw.githubusercontent.com/rebelot/kanagawa.nvim/master/LICENSE',
  },
];
