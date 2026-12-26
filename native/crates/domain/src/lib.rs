//! Snowdrop's domain model and the pure rules about it.
//!
//! Nothing here does I/O, reads a clock or knows about an interface. Backends translate their wire
//! formats into these types; nothing above them ever sees an envelope.

pub mod ids;
pub mod markdown;
pub mod message;
pub mod segments;
pub mod text;

pub use ids::{ContactId, ConversationId, ConversationKind, MessageId};
pub use message::{BodyRange, Message, RangeKind, TextStyle};
