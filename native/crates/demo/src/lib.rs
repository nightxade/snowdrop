//! A made-up Signal account that lives in memory: the demo, and what the interface is tested on.
//!
//! Everyone in it is invented, and nothing leaves the process. The same seed and time always give
//! the same world.

mod backend;
mod content;
mod images;
mod liveliness;
mod outside;
mod random;
mod script;
mod world;

pub use backend::{DemoBackend, Options, Phone};
pub use content::ImageKind;
pub use outside::Outside;
// What it is made of.
pub use outside::{
    Answer, Arriving, Control, GroupChange, Happening, MessageChange, News, Picture, Slow,
};
pub use script::{emoji, sticker};
pub use world::{Bulk, Chat, World, WorldOptions};
