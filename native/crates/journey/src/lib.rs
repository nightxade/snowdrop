//! Drives an app the way a person does: real key presses, clicks and wheel turns, on a private
//! Broadway display (part of GTK) that nobody sees.
//!
//! [`Display`] is the screen and the input devices. [`App`] is the program under test, asked about
//! what it shows through `snowdrop-inspector`.
//!
//! Popovers open too far down and right here, by the width of their shadow: GTK's Broadway backend
//! does not take it into account, as its Wayland and X11 ones do.

mod app;
mod bus;
mod display;
mod wire;

pub use app::{App, Colour, Node, WAIT_LIMIT};
pub use bus::Bus;
pub use display::{Button, Display, Key, Modifiers};
