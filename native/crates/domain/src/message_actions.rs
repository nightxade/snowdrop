//! What the user may do with a message: the one place every surface offering an action asks.

use serde::{Deserialize, Serialize};

use crate::conversation::Conversation;
use crate::editing::{can_edit_message, is_within_delete_window};
use crate::forward::is_forwardable;
use crate::groups::can_send_to_group;
use crate::ids::{ContactId, ConversationKind, Millis};
use crate::message::{Message, MessageKind, MessageStatus};
use crate::message_requests::{ContactLookup, is_conversation_blocked};

/// Why nothing can be sent into a chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Blocked,
    LeftGroup,
    AdminsOnly,
}

impl Refusal {
    pub fn message(self) -> &'static str {
        match self {
            Self::Blocked => "This chat is blocked. Unblock it to send anything here.",
            Self::LeftGroup => "You left this group.",
            Self::AdminsOnly => "Only admins can send messages in this group.",
        }
    }
}

/// Why the chat's settings (timer, name, description) cannot be changed for everyone. Who may edit
/// an announcement group's details is a permission of its own.
pub fn change_refusal(
    conversation: Option<&Conversation>,
    contact: &ContactLookup<'_>,
) -> Option<Refusal> {
    let conversation = conversation?;
    if is_conversation_blocked(conversation, contact) {
        Some(Refusal::Blocked)
    } else {
        (conversation.kind == ConversationKind::Group && conversation.left)
            .then_some(Refusal::LeftGroup)
    }
}

/// Why nothing can be sent. A message request is not refused (writing to it accepts it), nor is
/// an unknown chat.
pub fn send_refusal(
    conversation: Option<&Conversation>,
    contact: &ContactLookup<'_>,
    self_id: Option<&ContactId>,
) -> Option<Refusal> {
    change_refusal(conversation, contact)
        .or_else(|| (!can_send_to_group(conversation, self_id)).then_some(Refusal::AdminsOnly))
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts, not states"
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagePermissions {
    pub own: bool,
    pub failed: bool,
    pub pending: bool,
    /// The chat has a composer to answer in.
    pub can_compose: bool,
    pub can_retry: bool,
    pub can_reply: bool,
    pub can_edit: bool,
    pub can_react: bool,
    pub can_forward: bool,
    pub can_copy: bool,
    /// Delete for me; an unsent message is discarded instead.
    pub can_delete: bool,
    pub can_delete_for_everyone: bool,
    pub can_admin_delete: bool,
    pub can_pin: bool,
    pub can_show_details: bool,
    pub can_vote_poll: bool,
    pub can_end_poll: bool,
}

/// What the backend can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub pin: bool,
    pub admin_delete: bool,
    pub polls: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ActionFacts<'a> {
    pub self_id: Option<&'a ContactId>,
    pub conversation: Option<&'a Conversation>,
    /// Not a message request, not blocked.
    pub accepted: bool,
    /// Blocked: nothing is sent into it, though forwarding out of it is allowed.
    pub blocked: bool,
    pub capabilities: Capabilities,
    pub now: Millis,
}

pub fn message_permissions(message: &Message, facts: &ActionFacts<'_>) -> MessagePermissions {
    let ActionFacts {
        self_id,
        conversation,
        accepted,
        blocked,
        capabilities,
        now,
    } = *facts;
    let own = self_id == Some(&message.author_id);
    let failed = own && message.status == MessageStatus::Failed;
    let pending = message.id.is_pending();
    let admin = self_id.is_some_and(|me| conversation.is_some_and(|c| c.admin_ids.contains(me)));
    let normal = message.kind == MessageKind::Normal && !message.deleted;
    let deletable = is_within_delete_window(message, now, self_id);
    let writable = can_send_to_group(conversation, self_id);
    // Sending anything to the other side (edit, react, pin, delete for everyone) waits until the
    // request is accepted.
    let can_compose = accepted && writable;
    let sendable = !blocked && writable;
    // Answering or ending a poll needs it to exist for everyone already.
    let open_poll =
        normal && !pending && !failed && message.poll.as_ref().is_some_and(|p| !p.ended);
    MessagePermissions {
        own,
        failed,
        pending,
        can_compose,
        can_retry: failed && sendable,
        can_reply: normal && !failed && can_compose,
        can_edit: can_compose && can_edit_message(message, self_id, now),
        can_react: normal && !failed && can_compose,
        can_forward: (accepted || blocked) && is_forwardable(message),
        can_copy: normal && !message.body.is_empty(),
        can_delete: !failed,
        can_delete_for_everyone: own && normal && deletable && can_compose,
        can_admin_delete: normal
            && !own
            && admin
            && can_compose
            && conversation.is_some_and(|c| c.kind == ConversationKind::Group)
            && capabilities.admin_delete
            && deletable,
        can_pin: normal && !failed && can_compose && capabilities.pin,
        can_show_details: !failed && normal,
        can_vote_poll: open_poll && accepted && capabilities.polls,
        can_end_poll: open_poll && own && capabilities.polls && sendable,
    }
}

/// How a failed send's retry is worded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryCopy {
    pub status: &'static str,
    pub button: &'static str,
    pub menu_label: &'static str,
    /// Said when sending again could deliver the message twice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<&'static str>,
}

pub fn retry_copy(message: &Message) -> RetryCopy {
    if message.send_unconfirmed {
        RetryCopy {
            status: "May have sent",
            button: "Send again",
            menu_label: "Send again (may have sent)",
            warning: Some(
                "No answer came back, so it may have been sent. Sending again could deliver it twice.",
            ),
        }
    } else {
        RetryCopy {
            status: "Failed to send",
            button: "Retry",
            menu_label: "Retry sending",
            warning: None,
        }
    }
}
