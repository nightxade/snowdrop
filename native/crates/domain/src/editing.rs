//! When a message may be edited or deleted for everyone: the user's own text, within a day and at
//! most ten edits. Note-to-self is exempt from both limits.

use crate::attachments::is_voice_note;
use crate::ids::{ContactId, ConversationId, ConversationKind, Millis};
use crate::message::{Message, MessageKind, MessageStatus};
use crate::time::DAY;

/// An edit may be sent for this long after the message went out.
pub const EDIT_WINDOW_MS: Millis = DAY;
/// "Delete for everyone" works for this long.
pub const DELETE_WINDOW_MS: Millis = DAY;
pub const MAX_EDITS: u32 = 10;
/// An incoming edit to a message older than this (server time) is dropped.
pub const INCOMING_EDIT_WINDOW_MS: Millis = 2 * DAY;

/// The user's chat with themselves.
pub fn is_note_to_self(conversation: &ConversationId, self_id: Option<&ContactId>) -> bool {
    self_id.is_some_and(|me| conversation.parts() == Some((ConversationKind::Direct, me.as_str())))
}

fn is_ours(message: &Message, self_id: Option<&ContactId>) -> bool {
    self_id == Some(&message.author_id)
}

/// Whether the content can be edited: ours, with text, not a poll, sticker or voice message, and
/// inside the limits.
pub fn is_editable_content(message: &Message, self_id: Option<&ContactId>, now: Millis) -> bool {
    is_ours(message, self_id)
        && message.kind == MessageKind::Normal
        && !message.deleted
        && message.poll.is_none()
        && message.sticker.is_none()
        && !message.attachments.iter().any(is_voice_note)
        && !message.body.is_empty()
        && (is_note_to_self(&message.conversation_id, self_id)
            || (now.saturating_sub(message.sent_at) < EDIT_WINDOW_MS
                && message.edits.unwrap_or(0) < MAX_EDITS))
}

/// Editable content that has left the device; an unsent message is changed by its retry.
pub fn can_edit_message(message: &Message, self_id: Option<&ContactId>, now: Millis) -> bool {
    !message.id.is_pending()
        && message.status != MessageStatus::Failed
        && is_editable_content(message, self_id, now)
}

/// Whether an edit that reached the server at `server_at` comes too long after its target.
pub fn is_too_old_to_edit(
    target: &Message,
    server_at: Millis,
    self_id: Option<&ContactId>,
) -> bool {
    !is_note_to_self(&target.conversation_id, self_id)
        && server_at.saturating_sub(target.sent_at).saturating_abs() > INCOMING_EDIT_WINDOW_MS
}

/// Why an edit is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditRefusal {
    TooOld,
    TooManyEdits,
    /// Nothing the user could act on.
    NotEditable,
}

impl EditRefusal {
    pub fn message(self) -> String {
        match self {
            Self::TooOld => "Messages can only be edited for 24 hours.".to_owned(),
            Self::TooManyEdits => format!("A message can only be edited {MAX_EDITS} times."),
            Self::NotEditable => "This message can't be edited.".to_owned(),
        }
    }
}

pub fn edit_refusal(
    message: &Message,
    self_id: Option<&ContactId>,
    now: Millis,
) -> Option<EditRefusal> {
    if can_edit_message(message, self_id, now) {
        return None;
    }
    if is_ours(message, self_id) && !is_note_to_self(&message.conversation_id, self_id) {
        if now.saturating_sub(message.sent_at) >= EDIT_WINDOW_MS {
            return Some(EditRefusal::TooOld);
        }
        if message.edits.unwrap_or(0) >= MAX_EDITS {
            return Some(EditRefusal::TooManyEdits);
        }
    }
    Some(EditRefusal::NotEditable)
}

/// When a message is too old for both: from then on less can be done with it. `None` for one that no
/// time changes.
pub fn windows_close_at(message: &Message, self_id: Option<&ContactId>) -> Option<Millis> {
    let ages = is_ours(message, self_id) && !is_note_to_self(&message.conversation_id, self_id);
    // The window of a delete has its last moment in it.
    let last = EDIT_WINDOW_MS.max(DELETE_WINDOW_MS);
    ages.then(|| message.sent_at.saturating_add(last + 1))
}

/// Whether "delete for everyone" can still reach the others: recipients drop a later one, and
/// note-to-self only deletes here.
pub fn is_within_delete_window(
    message: &Message,
    now: Millis,
    self_id: Option<&ContactId>,
) -> bool {
    !is_note_to_self(&message.conversation_id, self_id)
        && now.saturating_sub(message.sent_at).saturating_abs() <= DELETE_WINDOW_MS
}
