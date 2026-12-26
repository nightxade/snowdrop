//! What can be forwarded: ordinary content. Never polls, deleted messages, system lines,
//! view-once media or anything empty or not yet sent.

use crate::attachments::is_voice_note;
use crate::message::{Message, MessageKind, MessageStatus};
use crate::text::trim;

/// Most chats one message goes to at once.
pub const MAX_FORWARD_TARGETS: usize = 5;

pub fn is_forwardable(message: &Message) -> bool {
    message.kind == MessageKind::Normal
        && !message.deleted
        && message.poll.is_none()
        && !message.view_once
        && !message.id.is_pending()
        && message.status != MessageStatus::Failed
        && (message.sticker.is_some()
            || !message.attachments.is_empty()
            || !trim(&message.body).is_empty())
}

/// Stickers and voice messages go out exactly as they are.
pub fn is_forward_editable(message: &Message) -> bool {
    message.sticker.is_none() && !message.attachments.iter().any(is_voice_note)
}
