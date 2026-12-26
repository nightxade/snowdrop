//! What happens: events become state, and what the user does goes out.

mod app;
pub mod account_snapshot;
pub mod attachment_cleanup;
pub mod catch_up;
pub mod contact_lines;
pub mod delete_sync;
pub mod deleted_messages;
pub mod directory;
pub mod early;
pub mod expiry;
pub mod groups;
pub mod held_ops;
pub mod held_receipts;
pub mod identities;
pub mod inbox;
pub mod message_requests;
pub mod phone_privacy;
pub mod post_connect;
pub mod previews;
pub mod profile;
pub mod queue;
pub mod read_state;
pub mod sent_markers;
pub mod system_line;

pub use app::{App, Stores};
pub use queue::Queue;
