//! Who is in the demo and what they say. All of it is invented.
//!
//! A line is markdown as typed in the composer, with `{@me}` for a mention of the user and `{@}`
//! for one of any other member.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;
use snowdrop_domain::conversation::GroupPermission;
use snowdrop_domain::ids::ConversationKind;

pub static CONTENT: LazyLock<Content> = LazyLock::new(|| {
    serde_json::from_str(include_str!("content.json")).expect("the demo's own content is valid")
});

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Content {
    pub me: Person,
    pub people: Vec<Person>,
    /// What anyone might say anywhere.
    pub casual_lines: Vec<String>,
    pub conversations: Vec<ChatScript>,
    pub spaces: Vec<Space>,
    pub sticker_packs: Vec<Pack>,
    /// Pictures of custom emoji, as `data:` URLs.
    pub custom_emoji: BTreeMap<String, String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Person {
    pub key: String,
    pub name: String,
    pub profile_name: Option<String>,
    pub about: Option<String>,
    pub about_emoji: Option<String>,
    pub shares_number: bool,
    /// Chatted with before, though the demo has no chat with them.
    pub profile_sharing: bool,
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts, not states"
)]
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatScript {
    pub key: String,
    pub kind: ConversationKind,
    /// A group's. A direct chat is called what the other person is.
    pub title: Option<String>,
    pub description: Option<String>,
    /// Everyone but the user.
    pub members: Vec<String>,
    #[serde(default)]
    pub admins: Vec<String>,
    #[serde(default)]
    pub group: GroupScript,
    /// What is said here when nothing is scripted.
    pub lines: Vec<String>,
    pub scripted: Vec<ScriptedMessage>,
    /// How much is said: about 1 for a few bursts a day.
    pub activity: f64,
    /// How many of the newest messages are unread.
    #[serde(default)]
    pub unread: usize,
    #[serde(default)]
    pub expire_timer_sec: u32,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub pinned: bool,
    /// People go on talking here while the demo runs.
    #[serde(default)]
    pub lively: bool,
    #[serde(default)]
    pub history_archived: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct GroupScript {
    pub pending: Vec<String>,
    pub requesting: Vec<String>,
    /// The group link is on.
    pub link: bool,
    pub permissions: PermissionScript,
}

/// Only what is not as in any new group.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PermissionScript {
    pub add_member: Option<GroupPermission>,
    pub edit_details: Option<GroupPermission>,
    pub send_messages: Option<GroupPermission>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptedMessage {
    pub days_ago: i64,
    pub hour: i64,
    pub minute: i64,
    pub author: String,
    pub text: Option<String>,
    pub images: Vec<ImageKind>,
    pub file: Option<FileScript>,
    pub sticker: Option<StickerScript>,
    #[serde(default)]
    pub custom_emoji: Vec<EmojiScript>,
    /// Answers the message that many entries before this one.
    pub reply_to: Option<usize>,
    /// The emoji and whose reaction it is.
    #[serde(default)]
    pub reactions: Vec<(String, String)>,
    #[serde(default)]
    pub edited: bool,
    #[serde(default)]
    pub deleted: bool,
    /// A system line in place of a message.
    pub system: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageKind {
    Peaks,
    Sunset,
    Bars,
    Palette,
    Garden,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileScript {
    pub file_name: String,
    pub content_type: String,
    pub size: u64,
}

#[derive(Debug, Deserialize)]
pub struct StickerScript {
    pub emoji: String,
}

#[derive(Debug, Deserialize)]
pub struct EmojiScript {
    pub name: String,
    /// Which of [`Content::custom_emoji`].
    pub image: String,
}

#[derive(Debug, Deserialize)]
pub struct Space {
    pub name: String,
    pub emoji: String,
    pub categories: Vec<Category>,
}

#[derive(Debug, Deserialize)]
pub struct Category {
    pub name: String,
    pub conversations: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Pack {
    #[serde(rename = "packId")]
    pub id: String,
    pub title: String,
    pub author: String,
    /// One sticker for each.
    pub emoji: Vec<String>,
    /// Otherwise it is only seen when someone sends one of its stickers.
    pub installed: bool,
}

impl Content {
    /// The first sticker for this emoji: its pack's id and its own.
    pub fn sticker_for(&self, emoji: &str) -> Option<(&str, u32)> {
        self.sticker_packs.iter().find_map(|pack| {
            let at = pack.emoji.iter().position(|e| e == emoji)?;
            Some((pack.id.as_str(), u32::try_from(at).ok()?))
        })
    }
}
