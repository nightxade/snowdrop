//! What a message's files are, and the ids they are known by.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::message::{Attachment, Message, QuotedAttachment};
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
    // As an inline data URL (the demo's pictures), and only so.
    let drawn = attachment
        .url
        .as_deref()
        .is_some_and(|url| url.starts_with("data:image/svg+xml"));
    if drawn && is_svg(&attachment.content_type) {
        AttachmentKind::Image
    } else {
        kind_of(&attachment.content_type)
    }
}

/// A content type without its parameters.
fn media_type(content_type: &str) -> String {
    let lower = lowercase(content_type);
    trim(lower.split(';').next().unwrap_or_default()).to_owned()
}

fn is_svg(content_type: &str) -> bool {
    media_type(content_type) == "image/svg+xml"
}

fn kind_of(content_type: &str) -> AttachmentKind {
    match media_type(content_type).as_str() {
        "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" | "image/avif"
        | "image/bmp" => AttachmentKind::Image,
        "video/mp4" | "video/webm" | "video/quicktime" => AttachmentKind::Video,
        "audio/mpeg" | "audio/mp4" | "audio/aac" | "audio/ogg" | "audio/webm" | "audio/wav"
        | "audio/x-wav" | "audio/flac" => AttachmentKind::Audio,
        _ => AttachmentKind::File,
    }
}

const UNITS: [(&str, u64); 4] = [
    ("KB", 1 << 10),
    ("MB", 1 << 20),
    ("GB", 1 << 30),
    ("TB", 1 << 40),
];

/// The size of a file: "812 B", "3.4 MB", "120 KB".
pub fn format_bytes(bytes: u64) -> String {
    size_in(&UNITS[..3], bytes)
}

/// Room on a disk, which can be a lot more.
pub fn format_space(bytes: u64) -> String {
    size_in(&UNITS, bytes)
}

fn size_in(units: &[(&str, u64)], bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let fits = units.iter().rfind(|(_, unit)| bytes >= *unit);
    let (name, unit) = *fits.unwrap_or(&UNITS[0]);
    // Halves are rounded up.
    let rounded = |parts: u64| (bytes.saturating_mul(2 * parts) + unit) / (2 * unit);
    if bytes < 10 * unit {
        let tenths = rounded(10);
        format!("{}.{} {name}", tenths / 10, tenths % 10)
    } else {
        format!("{} {name}", rounded(1))
    }
}

/// What a quote says of a file it does not show.
pub fn describe_quoted(file: &QuotedAttachment) -> &str {
    match kind_of(&file.content_type) {
        _ if is_svg(&file.content_type) => "Photo",
        AttachmentKind::Image if file.content_type.contains("gif") => "GIF",
        AttachmentKind::Image => "Photo",
        AttachmentKind::Video => "Video",
        AttachmentKind::Audio => "Audio",
        AttachmentKind::File => file.file_name.as_deref().unwrap_or("File"),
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
