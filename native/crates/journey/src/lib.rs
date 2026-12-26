//! Drives an app the way a person does: real key presses, clicks and wheel turns, on a private
//! Broadway display (part of GTK) that nobody sees.
//!
//! [`Display`] is the screen and the input devices. [`App`] is the program under test, asked about
//! what it shows through `snowdrop-inspector`.

mod app;
mod display;
mod wire;

pub use app::{App, Node};
pub use display::{Button, Display, Key, Modifiers};
