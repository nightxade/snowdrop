//! The window. What it shows is worked out in `snowdrop-view`; here it is drawn, and what the
//! user does is passed on.

mod avatar;
mod behind;
mod chat;
mod context;
mod controls;
mod dialogs;
mod downloads;
mod emoji;
mod fonts;
mod icon;
mod keyed;
mod keys;
mod menu;
mod microphone;
mod modal;
mod navigation;
mod near;
mod palette;
mod parts;
mod picking;
mod picture;
mod plan;
mod platform;
mod popover;
mod profile;
mod prose;
mod rail;
mod roving;
mod sidebar;
mod skeleton;
mod sounds;
mod stage;
mod steering;
mod stickers;
mod style;
mod theatre;
mod thumbs;
mod toasts;
mod viewer;
mod window;
mod wrap;

pub use picking::{Wanted, choose_files};
pub use platform::runtime;
pub use snowdrop_player::Output as Sound;
pub use window::{Options, Window};
