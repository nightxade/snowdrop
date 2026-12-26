//! Everything the user can have done by name: from the palette, a shortcut, a menu or a plugin.

mod ids;
pub mod key_layer;
mod key_token;
mod keybind;
pub mod record;
mod registry;
mod sequencer;

pub use ids::{
    DEFAULT_KEYBINDS, ZOOM_IN_ALIASES, core as core_ids, default_keybind, message as message_ids,
    navigation as navigation_ids,
};
pub use key_token::{format_key_token, key_token, parse_key_sequence};
pub use keybind::{KeyPress, Keybind};
pub use registry::{
    Command, Commands, DuplicateCommand, Focus, Registered, keybind_conflicts, resolve_keybinds,
};
pub use sequencer::{Binding, Fed, KeySequencer};
