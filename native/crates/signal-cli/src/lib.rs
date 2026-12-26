//! What signal-cli says, as our types, and our requests as its parameters.
//!
//! Nothing here does I/O or reads a clock: the transport, the event pump and the backend sit on top
//! and pass in what they know. Nothing from outside is trusted: a malformed item is dropped, never
//! the batch it came in.

pub mod capabilities;
pub mod directory;
pub mod errors;
pub mod group_changes;
mod group_lines;
pub mod history;
pub mod identity;
mod lenient;
pub mod media;
pub mod normalise;
pub mod params;
pub mod peers;
pub mod storage_keys;
pub mod transport;

mod archive;
mod backend;
mod chat;
mod files;
mod groups;
mod listings;
mod messaging;
mod people;
mod pump;
mod rpc;
mod session;
mod stickers;
pub mod wire;

pub use backend::{AccountListener, Options, SignalCliBackend, Thumbnail, Thumbnailer, Values};
pub use lenient::parse_json;
