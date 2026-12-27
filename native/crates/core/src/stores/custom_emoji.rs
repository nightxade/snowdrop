//! The user's own emoji: images, and short texts such as `¯\_(ツ)_/¯`, each under a `:name:`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::rc::Rc;

use base64::Engine as _;
use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use sha2::{Digest, Sha256};
use snowdrop_domain::text::{graphemes, trim, utf16_len};

use crate::backend::Media;
use crate::records::Json;

pub const CUSTOM_EMOJI_MAX_BYTES: usize = 256 * 1024;
/// In characters as people count them: a text emoticon is tiny, but still bounded.
pub const CUSTOM_EMOJI_TEXT_MAX_LENGTH: usize = 200;
pub const CUSTOM_EMOJI_NAME_MAX: usize = 32;
/// The library is bounded so that it cannot exhaust storage.
pub const LIBRARY_MAX: usize = 32;
const LIBRARY_MAX_UNITS: usize = 1400 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub enum EmojiBody {
    /// A `data:` URI of a PNG, JPEG, GIF or WebP.
    Image(Rc<str>),
    /// Sent as ordinary text in place of its `:name:`.
    Text(Rc<str>),
}

impl fmt::Debug for EmojiBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Image(_) => "Image",
            Self::Text(_) => "Text",
        })
    }
}

/// Only [`CustomEmoji::parse`] and the constructors make one, so it is always valid.
#[derive(Clone, PartialEq, Eq)]
pub struct CustomEmoji {
    name: String,
    body: EmojiBody,
}

impl fmt::Debug for CustomEmoji {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomEmoji").finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EmojiError {
    #[error("Use a valid emoji and a name with 1–32 letters, numbers, +, - or _.")]
    Invalid,
    #[error("Your emoji collection is full. Remove an emoji before adding another.")]
    Full,
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '+' | '-')
}

pub fn is_emoji_name(name: &str) -> bool {
    (1..=CUSTOM_EMOJI_NAME_MAX).contains(&name.len()) && name.chars().all(is_name_char)
}

/// A text emoticon's body, trimmed: one line, without control characters.
pub fn parse_emoticon_text(text: &str) -> Option<&str> {
    let text = trim(text);
    let fits = graphemes(text).nth(CUSTOM_EMOJI_TEXT_MAX_LENGTH).is_none();
    (!text.is_empty() && !text.chars().any(char::is_control) && fits).then_some(text)
}

fn is_image_data(url: &str) -> bool {
    if url.len() * 3 > CUSTOM_EMOJI_MAX_BYTES * 4 + 64 * 3 {
        return false;
    }
    let Some((kind, payload)) = url
        .strip_prefix("data:image/")
        .and_then(|rest| rest.split_once(";base64,"))
    else {
        return false;
    };
    let data = payload.trim_end_matches('=');
    matches!(kind, "png" | "jpeg" | "gif" | "webp")
        && !payload.is_empty()
        && payload.len().is_multiple_of(4)
        && payload.len() - data.len() <= 2
        && data
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

impl CustomEmoji {
    pub fn image(name: &str, data_url: &str) -> Option<Self> {
        (is_emoji_name(name) && is_image_data(data_url)).then(|| Self {
            name: name.to_owned(),
            body: EmojiBody::Image(data_url.into()),
        })
    }

    pub fn text(name: &str, text: &str) -> Option<Self> {
        let text = parse_emoticon_text(text)?;
        is_emoji_name(name).then(|| Self {
            name: name.to_owned(),
            body: EmojiBody::Text(text.into()),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn body(&self) -> &EmojiBody {
        &self.body
    }

    /// Reads a stored entry.
    pub fn parse(value: &Json) -> Option<Self> {
        let name = value.get("name")?.as_str()?;
        match value.get("kind").map(Json::as_str) {
            Some(Some("text")) => Self::text(name, value.get("text")?.as_str()?),
            // Without a kind it is from before text emoticons: an image.
            None | Some(Some("image")) => Self::image(name, value.get("dataUrl")?.as_str()?),
            Some(_) => None,
        }
    }

    pub fn to_json(&self) -> Json {
        let (kind, key, value) = match &self.body {
            EmojiBody::Image(url) => ("image", "dataUrl", url),
            EmojiBody::Text(text) => ("text", "text", text),
        };
        Json::object([
            ("kind", Json::from(kind)),
            ("name", Json::from(self.name.as_str())),
            (key, Json::from(&**value)),
        ])
    }

    /// In UTF-16 units, as the old app counts.
    fn weight(&self) -> usize {
        match &self.body {
            EmojiBody::Image(value) | EmojiBody::Text(value) => utf16_len(value),
        }
    }
}

/// How many of `emoji`, from the start, the library has room for.
fn room_for(emoji: &[CustomEmoji]) -> usize {
    let mut size = 0;
    emoji
        .iter()
        .take(LIBRARY_MAX)
        .take_while(|e| {
            size += e.weight();
            size <= LIBRARY_MAX_UNITS
        })
        .count()
}

/// The first of each name, as far as there is room.
pub fn bounded_library(emoji: impl IntoIterator<Item = CustomEmoji>) -> Vec<CustomEmoji> {
    let mut names = HashSet::new();
    let mut out: Vec<CustomEmoji> = emoji
        .into_iter()
        .filter(|e| names.insert(e.name.clone()))
        .collect();
    out.truncate(room_for(&out));
    out
}

pub fn parse_library(value: Option<&Json>) -> Vec<CustomEmoji> {
    let items = value.and_then(Json::as_array).unwrap_or_default();
    bounded_library(items.iter().filter_map(CustomEmoji::parse))
}

/// Adds `emoji`, or puts it where the one of its name was.
pub(crate) fn with_emoji(
    library: &[CustomEmoji],
    emoji: CustomEmoji,
) -> Result<Vec<CustomEmoji>, EmojiError> {
    let mut next = library.to_vec();
    match next.iter_mut().find(|e| e.name == emoji.name) {
        Some(held) => *held = emoji,
        None => next.push(emoji),
    }
    if room_for(&next) < next.len() {
        return Err(EmojiError::Full);
    }
    Ok(next)
}

/// The `:name:` tokens in `text`, as byte ranges with the name, left to right.
pub fn tokens(text: &str) -> impl Iterator<Item = (std::ops::Range<usize>, &str)> {
    let mut from = 0;
    std::iter::from_fn(move || {
        while let Some(colon) = text[from..].find(':') {
            let start = from + colon;
            let rest = &text[start + 1..];
            let length = rest.find(|c| !is_name_char(c)).unwrap_or(rest.len());
            if (1..=CUSTOM_EMOJI_NAME_MAX).contains(&length) && rest[length..].starts_with(':') {
                from = start + length + 2;
                return Some((start..from, &rest[..length]));
            }
            from = start + 1;
        }
        None
    })
}

/// The distinct names in `text`, in the order first seen.
pub fn extract_names(text: &str) -> Vec<&str> {
    let mut seen = HashSet::new();
    tokens(text)
        .map(|(_, name)| name)
        .filter(|name| seen.insert(*name))
        .collect()
}

/// Puts each text emoticon's text in place of its token. This has to happen before markdown and
/// mention ranges are worked out, since it changes lengths; `escape` keeps markdown from reading
/// the inserted text.
pub fn expand_text_emoticons(
    text: &str,
    library: &[CustomEmoji],
    escape: impl Fn(&str) -> String,
) -> String {
    let by_name: HashMap<&str, &str> = library
        .iter()
        .filter_map(|e| match &e.body {
            EmojiBody::Text(body) => Some((e.name.as_str(), &**body)),
            EmojiBody::Image(_) => None,
        })
        .collect();
    let mut out = String::new();
    let mut copied = 0;
    for (range, name) in tokens(text) {
        if let Some(body) = by_name.get(name) {
            out.push_str(&text[copied..range.start]);
            out.push_str(&escape(body));
            copied = range.end;
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// The picture in a `data:` URI.
pub fn image_of(data_url: &str) -> Option<Media> {
    // Written by whatever program the picture came from, some of which leave stray bits at the end.
    let lenient = GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true);
    let (kind, payload) = data_url.strip_prefix("data:")?.split_once(";base64,")?;
    let bytes = GeneralPurpose::new(&alphabet::STANDARD, lenient)
        .decode(payload)
        .ok()?;
    Some(Media {
        content_type: kind.to_owned(),
        bytes: bytes.into(),
    })
}

/// The content key of an emoji image: the SHA-256, in hex, of its `data:` URI. A sent message holds
/// this, and the image is stored once under it.
pub fn emoji_image_key(data_url: &str) -> String {
    use std::fmt::Write as _;
    let mut key = String::with_capacity(64);
    for byte in Sha256::digest(data_url.as_bytes()) {
        let _ = write!(key, "{byte:02x}");
    }
    key
}

/// How many images [`RecentImages`] keeps.
const RECENT_IMAGES: usize = 48;

/// Images by content key, so that a message just sent shows its emoji without a trip to storage.
#[derive(Default)]
pub struct RecentImages(VecDeque<(String, Rc<str>)>);

impl fmt::Debug for RecentImages {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecentImages").finish_non_exhaustive()
    }
}

impl RecentImages {
    pub fn remember(&mut self, key: &str, data_url: Rc<str>) {
        self.0.retain(|(k, _)| k != key);
        self.0.push_back((key.to_owned(), data_url));
        if self.0.len() > RECENT_IMAGES {
            self.0.pop_front();
        }
    }

    pub fn recall(&self, key: &str) -> Option<Rc<str>> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, url)| Rc::clone(url))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_data_url_is_bounded_and_only_an_inline_image() {
        let png = |payload: &str| format!("data:image/png;base64,{payload}");
        assert!(CustomEmoji::image("a", &png("aGVsbG8=")).is_some());
        for bad in [
            "https://example.com/a.png".to_owned(),
            "data:image/svg+xml;base64,aGVsbG8=".to_owned(),
            png("broken="),
            png(""),
            png("a==="),
            png(&"A".repeat(400_000)),
        ] {
            assert!(CustomEmoji::image("a", &bad).is_none());
        }
        assert!(CustomEmoji::image("../file", &png("aGk=")).is_none());
    }

    #[test]
    fn an_emoticon_is_one_line_of_at_most_two_hundred_characters() {
        assert_eq!(parse_emoticon_text("  ok  "), Some("ok"));
        for bad in ["", "   ", "a\nb", "tab\there", &"x".repeat(201)] {
            assert_eq!(parse_emoticon_text(bad), None);
        }
        assert!(parse_emoticon_text(&"🇫🇷".repeat(200)).is_some());
    }

    #[test]
    fn the_latest_images_are_recalled() {
        let mut recent = RecentImages::default();
        for n in 0..48 {
            recent.remember(&n.to_string(), "x".into());
        }
        recent.remember("0", "y".into());
        recent.remember("new", "z".into());
        assert_eq!(recent.recall("0").as_deref(), Some("y"));
        assert_eq!(recent.recall("1"), None);
    }
}
