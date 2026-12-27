//! Snowdrop's domain model and the pure rules about it.
//!
//! Nothing here does I/O, reads a clock or knows about an interface. Backends translate their wire
//! formats into these types; nothing above them ever sees an envelope.

pub mod attachments;
pub mod avatar;
pub mod body_limit;
pub mod color;
pub mod contact;
pub mod contacts;
pub mod conversation;
pub mod editing;
pub mod forward;
pub mod fuzzy;
pub mod gallery;
pub mod group_lines;
pub mod group_messages;
pub mod groups;
pub mod ids;
pub mod limits;
pub mod links;
pub mod markdown;
pub mod markdown_writer;
pub mod mentions;
pub mod message;
pub mod message_actions;
pub mod message_ops;
pub mod message_requests;
pub mod numbers;
pub mod poll;
pub mod profile;
pub mod reaction_emoji;
pub mod recipient;
pub mod search_text;
pub mod segments;
pub mod summary;
pub mod text;
pub mod time;
pub mod timeline_lines;

pub use ids::{ContactId, ConversationId, ConversationKind, MessageId, Seq};
pub use message::{BodyRange, Message, RangeKind, TextStyle};
