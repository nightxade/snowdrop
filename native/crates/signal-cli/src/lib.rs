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
pub mod sse;
pub mod storage_keys;
pub mod wire;

pub use lenient::parse_json;
