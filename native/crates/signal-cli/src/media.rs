//! Files and pictures: what their bytes are, what they may be shown as, and what is refused.
//!
//! signal-cli hands files over only as base64, and takes them as data URIs or paths.

use std::sync::Arc;

use base64::Engine;
use base64::alphabet;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use snowdrop_core::backend::{Media, OutgoingFile, OutgoingPreview};
use snowdrop_core::error::{Error, ErrorKind, Result};
use snowdrop_domain::limits::MAX_ATTACHMENT_BYTES;
use snowdrop_domain::message::{Attachment, LinkPreview};
use snowdrop_domain::text::{lowercase, trim};

use crate::errors::failure;
use crate::params::{PreviewParam, data_uri};

/// Past this a file goes by path, where that can be done.
pub const STAGE_FROM_BYTES: u64 = 8 * 1024 * 1024;
/// The largest file sent inline to a daemon without [`snowdrop_core::backend::Feature::LargeRequests`]:
/// its base64 must stay under the 20,000,000 characters a signal-cli JSON string may have.
pub const MAX_INLINE_BYTES: u64 = 14_000_000;
pub const MAX_PREVIEW_IMAGE_BYTES: usize = 2 * 1024 * 1024;
/// Pictures kept at once, `getAvatar` calls at once, and how long "no picture" is trusted.
pub const AVATAR_CACHE_ENTRIES: usize = 400;
pub const AVATAR_CONCURRENCY: usize = 3;
pub const AVATAR_MISS_TTL_MS: i64 = 5 * 60_000;
/// Real avatars are at most a few hundred KB.
const MAX_AVATAR_BASE64: usize = 4 * 1024 * 1024;

const FORGIVING: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

/// Base64 as a browser's `atob` reads it: white space skipped, padding optional.
pub fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut packed: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if packed.len().is_multiple_of(4) {
        for _ in 0..2 {
            if packed.last() == Some(&b'=') {
                packed.pop();
            }
        }
    }
    if packed.contains(&b'=') {
        return None;
    }
    FORGIVING.decode(packed).ok()
}

fn bytes_of(base64: &str) -> Result<Vec<u8>> {
    decode_base64(base64).ok_or_else(|| {
        failure(
            ErrorKind::InvalidResponse,
            "The attachment data is not valid base64",
        )
    })
}

/// The type of an avatar by its first bytes (signal-cli keeps them without one). Only pictures: an
/// SVG or a page is not shown.
pub fn sniff_avatar_type(base64: &str) -> Option<&'static str> {
    let start: String = base64.chars().take(24).collect();
    let head = decode_base64(&start)?;
    if head.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if head.starts_with(b"\x89PNG") {
        Some("image/png")
    } else if head.starts_with(b"GIF8") {
        Some("image/gif")
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// `getAvatar`'s answer as a picture, or `None` for none worth showing.
pub fn avatar_media(base64: &str) -> Option<Media> {
    let content_type = sniff_avatar_type(base64).filter(|_| base64.len() <= MAX_AVATAR_BASE64)?;
    Some(Media {
        content_type: content_type.to_owned(),
        bytes: Arc::from(decode_base64(base64)?),
    })
}

/// `getAvatar` says "no avatar" and "no such person" as ordinary errors.
pub fn is_missing_avatar(error: &Error) -> bool {
    matches!(error.kind, ErrorKind::User | ErrorKind::Unregistered)
}

/// The sender chose a file's type, and a page or an SVG could run scripts: only known media types
/// are passed on, and the rest as plain bytes.
pub fn safe_media_type(content_type: &str) -> &'static str {
    const SAFE: [&str; 22] = [
        "image/png",
        "image/jpeg",
        "image/gif",
        "image/webp",
        "image/avif",
        "image/bmp",
        "image/heic",
        "image/heif",
        "video/mp4",
        "video/webm",
        "video/quicktime",
        "video/3gpp",
        "audio/mpeg",
        "audio/mp4",
        "audio/aac",
        "audio/ogg",
        "audio/opus",
        "audio/webm",
        "audio/wav",
        "audio/x-wav",
        "audio/flac",
        "audio/amr",
    ];
    let bare = trim(content_type.split(';').next().unwrap_or_default());
    let bare = lowercase(bare);
    SAFE.into_iter()
        .find(|&safe| safe == bare)
        .unwrap_or("application/octet-stream")
}

/// `getAttachment`'s answer, under a safe type.
pub fn attachment_media(content_type: &str, base64: &str) -> Result<Media> {
    Ok(Media {
        content_type: safe_media_type(content_type).to_owned(),
        bytes: Arc::from(bytes_of(base64)?),
    })
}

/// `getSticker` gives bytes with no type. PNG covers animated PNG; anything else is taken for
/// WebP, by far the common case.
pub fn sniff_sticker_media_type(bytes: &[u8]) -> &'static str {
    if bytes.len() >= 8 && bytes.starts_with(b"\x89PNG") {
        "image/png"
    } else {
        "image/webp"
    }
}

pub fn sticker_media(base64: &str) -> Result<Media> {
    let bytes = bytes_of(base64)?;
    Ok(Media {
        content_type: sniff_sticker_media_type(&bytes).to_owned(),
        bytes: Arc::from(bytes),
    })
}

/// The longest edge of the preview kept of a sent picture, for a screen of this pixel density:
/// sharp, but never huge.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to the range first"
)]
pub fn thumbnail_edge(pixel_ratio: f64) -> u32 {
    let ratio = if pixel_ratio.is_finite() && pixel_ratio > 0.0 {
        pixel_ratio
    } else {
        1.0
    };
    // A photo is shown at up to 400 logical pixels.
    (400.0 * ratio).ceil().clamp(512.0, 1600.0) as u32
}

fn refused(message: String) -> Error {
    failure(ErrorKind::User, message)
}

/// Refuses a file that no route can send.
pub fn check_outgoing(file_name: &str, size: u64) -> Result<()> {
    if size == 0 {
        Err(refused(format!("\"{file_name}\" is empty.")))
    } else if size > MAX_ATTACHMENT_BYTES {
        Err(refused(format!("\"{file_name}\" is larger than 100 MB.")))
    } else {
        Ok(())
    }
}

/// Refuses a file too large to go inline to a daemon that takes only short requests.
pub fn check_inline(file_name: &str, size: u64, long_requests: bool) -> Result<()> {
    if long_requests || size <= MAX_INLINE_BYTES {
        return Ok(());
    }
    Err(refused(format!(
        "\"{file_name}\" is too large to send from the browser (over {} MB). The desktop app sends \
         files of up to 100 MB.",
        MAX_INLINE_BYTES / 1_000_000
    )))
}

fn or_octet_stream(content_type: &str) -> String {
    if content_type.is_empty() {
        "application/octet-stream".to_owned()
    } else {
        content_type.to_owned()
    }
}

/// Our own record of a file we sent: the daemon echoes nothing back.
pub fn outgoing_record(file: &OutgoingFile, id: String, size: u64) -> Attachment {
    Attachment {
        id,
        content_type: or_octet_stream(&file.content_type),
        file_name: Some(file.name.clone()),
        size: Some(size),
        voice_note: file.voice_note,
        ..Attachment::default()
    }
}

/// A preview as sent, and our record of it. `image` is the bytes of the preview's picture, which is
/// left out when it is empty or over [`MAX_PREVIEW_IMAGE_BYTES`].
pub fn encode_preview(
    preview: &OutgoingPreview,
    image: Option<&[u8]>,
    id: String,
) -> Result<(PreviewParam, LinkPreview)> {
    let description = preview.description.clone().filter(|d| !d.is_empty());
    let mut record = LinkPreview {
        url: preview.url.clone(),
        title: Some(preview.title.clone()).filter(|t| !t.is_empty()),
        description: description.clone(),
        image: None,
    };
    let mut param = PreviewParam {
        url: preview.url.clone(),
        title: record.title.clone().unwrap_or_else(|| preview.url.clone()),
        description,
        image: None,
    };
    let image = image.filter(|b| !b.is_empty() && b.len() <= MAX_PREVIEW_IMAGE_BYTES);
    if let (Some(file), Some(bytes)) = (&preview.image, image) {
        param.image = Some(data_uri(&file.content_type, "preview", bytes)?);
        let shown = safe_media_type(&file.content_type);
        record.image = Some(Attachment {
            id,
            content_type: or_octet_stream(&file.content_type),
            size: u64::try_from(bytes.len()).ok(),
            url: Some(format!(
                "data:{shown};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            )),
            width: file.size.map(|s| s.0),
            height: file.size.map(|s| s.1),
            ..Attachment::default()
        });
    }
    Ok((param, record))
}
