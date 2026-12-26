//! The window. What it shows is worked out in `snowdrop-view`; here it is drawn, and what the
//! user does is passed on.

mod context;
mod fonts;
mod icon;
mod keyed;
mod keys;
mod menu;
mod navigation;
mod parts;
mod platform;
mod rail;
mod roving;
mod sidebar;
mod style;
mod toasts;
mod window;

pub use platform::runtime;
pub use window::{Options, Window};
