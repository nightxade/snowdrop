//! What a message says in one line, wherever it is shown outside itself: the chat list, a
//! notification, the screen reader.

use crate::ids::ContactId;
use crate::message::{Attachment, Message};
use crate::poll::{POLL_EMOJI, poll_preview_text};
use crate::segments::{Spoilers, plain_text};
use crate::text::{is_space, strip_bidi_controls};

/// Whether a poll is prefixed with its icon; a screen reader does without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollIcon {
    Shown,
    Hidden,
}

fn attachment_label(attachments: &[Attachment]) -> Option<String> {
    let first = attachments.first()?;
    let kind = first.content_type.as_str();
    Some(if kind.starts_with("image/") {
        match attachments.len() {
            1 => "Photo".to_owned(),
            count => format!("{count} photos"),
        }
    } else if kind.starts_with("video/") {
        "Video".to_owned()
    } else if kind.starts_with("audio/") {
        "Voice message".to_owned()
    } else {
        first.file_name.clone().unwrap_or_else(|| "File".to_owned())
    })
}

/// Mentions resolved and spoilers masked; without text, the poll, sticker or attachment speaks for
/// the message. Empty when there is nothing at all.
pub fn message_summary(
    message: &Message,
    name_for: &dyn Fn(&ContactId) -> String,
    icon: PollIcon,
) -> String {
    let text = plain_text(&message.body, &message.ranges, name_for, Spoilers::Mask);
    let line = strip_bidi_controls(&text)
        .split(is_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if !line.is_empty() {
        return line;
    }
    if let Some(poll) = &message.poll {
        let question = poll_preview_text(&poll.question);
        return match icon {
            PollIcon::Shown => format!("{POLL_EMOJI} {question}"),
            PollIcon::Hidden => question,
        };
    }
    if let Some(sticker) = &message.sticker {
        return match sticker.emoji.as_deref() {
            Some(emoji) if !emoji.is_empty() => format!("{emoji} Sticker"),
            _ => "Sticker".to_owned(),
        };
    }
    attachment_label(&message.attachments).unwrap_or_default()
}
