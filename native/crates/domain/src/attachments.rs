//! What a message's files are, and the ids they are known by.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::message::{Attachment, Message};
use crate::text::{lowercase, trim};

/// Every file a message holds, shown or not, each id once.
pub fn attachment_ids_of(message: &Message) -> Vec<&str> {
    let previews = message.previews.iter().flatten();
    let emoji = message.custom_emoji.iter().flatten();
    let sticker = message.sticker.as_ref();
    let mut seen = BTreeSet::new();
    message
        .attachments
        .iter()
        .chain(previews.filter_map(|p| p.image.as_ref()))
        .chain(emoji.map(|e| &e.attachment))
        .chain(sticker.and_then(|s| s.backup_attachment.as_ref()))
        .map(|a| a.id.as_str())
        .chain(
            message
                .unshown_attachment_ids
                .iter()
                .flatten()
                .map(String::as_str),
        )
        .filter(|&id| !id.is_empty() && seen.insert(id))
        .collect()
}

/// The longest attachment id the desktop shell lets through.
const MAX_ATTACHMENT_ID_BYTES: usize = 512;

/// The shell's own rule for a plain id, so that one it would refuse never takes a whole request
/// down with it.
pub fn is_deletable_attachment_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ATTACHMENT_ID_BYTES
        && !id.contains("..")
        && !id.contains(|c: char| c == '/' || c == '\\' || c.is_control())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttachmentKind {
    Image,
    Video,
    Audio,
    File,
}

/// By an allow-list: the type is the sender's claim, so anything else is a plain file.
pub fn attachment_kind(attachment: &Attachment) -> AttachmentKind {
    let lower = lowercase(&attachment.content_type);
    let kind = trim(lower.split(';').next().unwrap_or_default());
    match kind {
        "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" | "image/avif"
        | "image/bmp" => AttachmentKind::Image,
        // Only as an inline data URL (the demo's pictures).
        "image/svg+xml"
            if attachment
                .url
                .as_deref()
                .is_some_and(|url| url.starts_with("data:image/svg+xml")) =>
        {
            AttachmentKind::Image
        }
        "video/mp4" | "video/webm" | "video/quicktime" => AttachmentKind::Video,
        "audio/mpeg" | "audio/mp4" | "audio/aac" | "audio/ogg" | "audio/webm" | "audio/wav"
        | "audio/x-wav" | "audio/flac" => AttachmentKind::Audio,
        _ => AttachmentKind::File,
    }
}

/// The sender's flag, or an audio file with no name (older Android clients set no flag).
pub fn is_voice_note(attachment: &Attachment) -> bool {
    attachment.voice_note
        || (lowercase(&attachment.content_type).starts_with("audio/")
            && attachment.file_name.as_deref().is_none_or(str::is_empty))
}

/// The longest voice note: an hour.
pub const VOICE_NOTE_MAX_SECONDS: u32 = 60 * 60;
