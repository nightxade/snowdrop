//! Snowdrop's theme engine, with the TypeScript (`src/core/themes`) as its oracle.

mod builtin;
pub mod color;
mod credits;
pub mod custom;
pub mod engine;
pub mod gtk_css;
mod hooks;
mod js;
pub mod palettes;
pub mod sanitize;
pub mod tokens;
pub mod values;
pub mod zoom;

pub use builtin::{
    ACCENT_PRESETS, DEFAULT_THEME_ID, SNOWDROP_FAMILY, Theme, ThemeKind, builtin_themes, dusk,
    find_theme, group_by_family,
};
pub use credits::{THEME_CREDITS, ThemeCredit};
pub use hooks::STYLE_HOOKS;
