//! A made-up Signal account that lives in memory: the demo, and what the interface is tested on.
//!
//! Everyone in it is invented, and nothing leaves the process. The same seed and time always give
//! the same world.

mod backend;
mod content;
mod images;
mod liveliness;
mod random;
mod script;
mod world;

pub use backend::{DemoBackend, Options, Phone};
pub use content::ImageKind;
pub use script::{emoji, sticker};
pub use world::{Bulk, Chat, World, WorldOptions};
