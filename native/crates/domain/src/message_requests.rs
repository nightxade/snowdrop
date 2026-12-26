//! A chat the user has not accepted yet. The user's own note-to-self is always accepted; a direct
//! chat is when the peer is someone they know, a group when any other member is; and either when
//! it was accepted, or written in, on this device. A blocked chat is its own state.

use serde::{Deserialize, Serialize};

use crate::contact::Contact;
use crate::conversation::Conversation;
use crate::ids::{ContactId, ConversationKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageRequestState {
    Accepted,
    Request,
    Blocked,
}

/// Finds a contact by id.
pub type ContactLookup<'a> = dyn Fn(&str) -> Option<&'a Contact> + 'a;

pub struct RequestFacts<'a> {
    pub self_id: Option<&'a ContactId>,
    pub contact: &'a ContactLookup<'a>,
    /// Accepted here, written in here, or there before message requests existed.
    pub accepted_here: bool,
}

impl std::fmt::Debug for RequestFacts<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RequestFacts")
            .field("self_id", &self.self_id)
            .field("accepted_here", &self.accepted_here)
            .finish_non_exhaustive()
    }
}

/// The user themselves, a saved contact, or someone sharing profiles with the user.
pub fn is_trusted_contact(contact: Option<&Contact>) -> bool {
    contact.is_some_and(|c| c.is_self || c.profile_sharing || c.in_contacts)
}

/// Whether the user blocked it: the peer of a direct chat, or the group.
pub fn is_conversation_blocked(conversation: &Conversation, contact: &ContactLookup<'_>) -> bool {
    match conversation.id.parts() {
        Some((ConversationKind::Direct, peer)) => contact(peer).is_some_and(|c| c.blocked),
        _ => conversation.blocked,
    }
}

/// Leaving blocking aside. An id that cannot be read is not held back.
pub fn is_conversation_accepted(conversation: &Conversation, facts: &RequestFacts<'_>) -> bool {
    let trusted = |id: &str| is_trusted_contact((facts.contact)(id));
    let me = facts.self_id.map(ContactId::as_str);
    facts.accepted_here
        || match conversation.id.parts() {
            None => true,
            Some((ConversationKind::Direct, peer)) => me == Some(peer) || trusted(peer),
            Some((ConversationKind::Group, _)) => conversation
                .member_ids
                .iter()
                .map(ContactId::as_str)
                .any(|id| me != Some(id) && trusted(id)),
        }
}

pub fn message_request_state(
    conversation: &Conversation,
    facts: &RequestFacts<'_>,
) -> MessageRequestState {
    if is_conversation_blocked(conversation, facts.contact) {
        MessageRequestState::Blocked
    } else if is_conversation_accepted(conversation, facts) {
        MessageRequestState::Accepted
    } else {
        MessageRequestState::Request
    }
}
