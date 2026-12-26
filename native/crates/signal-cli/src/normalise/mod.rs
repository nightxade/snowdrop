//! A signal-cli envelope as events. Pure: the same input gives the same output.
//!
//! Nothing here asks the daemon anything. What needs that (a changed group to list again, synced
//! contacts) comes back as an intent for the backend to act on.

mod content;
pub mod directory;
mod envelope;
pub(crate) mod ranges;

use std::fmt;

use snowdrop_core::backend::Event;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId};

use crate::identity::SelfIdentity;

pub(crate) use content::system_line;
pub use envelope::{TYPING_STALE_MS, normalise_receive};
pub use ranges::{mention_params, style_from_wire, text_style_params};

/// What the backend knows and the envelope does not.
pub struct Context<'a> {
    pub identity: &'a SelfIdentity,
    /// A peer's number or ACI as the one their chat is kept under, so that it does not fork when
    /// the daemon starts to address them by the other.
    pub resolve_peer: &'a dyn Fn(&str) -> String,
    /// The name for system texts, when known.
    pub name_of: &'a dyn Fn(&str) -> Option<String>,
    pub now: Millis,
    /// Why something was skipped. Never names anyone or says what they wrote.
    pub skipped: &'a dyn Fn(&'static str),
}

impl fmt::Debug for Context<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Context")
    }
}

impl Context<'_> {
    /// Ours first (an alias of ours always wins), then the peer's own.
    pub(crate) fn resolve(&self, id: &str) -> String {
        if self.identity.is_self(id) {
            self.identity.self_id().to_owned()
        } else {
            (self.resolve_peer)(id)
        }
    }
}

/// What an envelope asks of the backend.
#[derive(Clone, PartialEq)]
pub enum AdapterEvent {
    /// To pass on as it is.
    Event(Event),
    /// A chat's disappearing timer changed: patch the chat that is held.
    ExpirationChanged { chat: ConversationId, seconds: u32 },
    /// A group changed: list it again, compare, and say what is different.
    GroupChanged {
        group_id: String,
        chat: ConversationId,
        actor: ContactId,
        sent_at: Millis,
    },
    /// Contacts, groups or the block list were synced from the phone: list both again.
    ContactsChanged,
    /// A sync message signal-cli's JSON says nothing about. What it may have changed (who is
    /// accepted, blocked or hidden) is read again soon.
    DirectoryHint { sync_type: Option<String> },
}

impl fmt::Debug for AdapterEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Event(_) => "Event",
            Self::ExpirationChanged { .. } => "ExpirationChanged",
            Self::GroupChanged { .. } => "GroupChanged",
            Self::ContactsChanged => "ContactsChanged",
            Self::DirectoryHint { .. } => "DirectoryHint",
        })
    }
}
