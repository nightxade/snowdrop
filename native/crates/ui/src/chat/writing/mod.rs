//! What the composer and the editor of a message are both made of.

mod block;
mod field;
mod link;
mod suggestions;

pub use field::{Field, Press};
pub use link::LinkBar;
