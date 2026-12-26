//! What goes into and comes out of a backend's calls.

use std::fmt;
use std::sync::Arc;

use snowdrop_domain::conversation::{GroupLinkMode, GroupPermission};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{
    Attachment, BodyRange, LinkPreview, Message, Quote, StickerContent,
};
use snowdrop_domain::text::trim;
use snowdrop_domain::{ContactId, ConversationId, MessageId};

use super::FileData;
use crate::error::Error;

/// A picture, a sound or a file, held as long as someone shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Media {
    /// The sender chose it: adapters pass on only picture, sound and video types they know, and
    /// `application/octet-stream` for the rest.
    pub content_type: String,
    pub bytes: Arc<[u8]>,
}

impl fmt::Debug for Media {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Media({}, {} bytes)",
            self.content_type,
            self.bytes.len()
        )
    }
}

impl fmt::Debug for FileData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Memory(bytes) => write!(f, "Memory({} bytes)", bytes.len()),
            Self::Disk(_) => f.write_str("Disk"),
        }
    }
}

/// A file the user picked, before it is uploaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingFile {
    pub name: String,
    pub content_type: String,
    pub data: FileData,
    /// Width and height, for a picture: its place in the chat is known before it loads.
    pub size: Option<(u32, u32)>,
    /// Signal marks the whole message as a voice note, so it is that message's only file.
    pub voice_note: bool,
}

/// A custom emoji used as `:name:` in a body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingEmoji {
    pub name: String,
    pub image: Media,
}

/// The preview the composer made of a link in the draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingPreview {
    pub url: String,
    pub title: String,
    pub description: Option<String>,
    pub image: Option<OutgoingFile>,
}

/// A question with 2 to 10 answers, already tidied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingPoll {
    pub question: String,
    pub options: Vec<String>,
    pub allow_multiple: bool,
}

impl OutgoingPoll {
    /// As the user typed it: spaces around it trimmed, blank answers left out.
    #[must_use]
    pub fn tidied(self) -> Self {
        let options = self.options.iter().map(|o| trim(o).to_owned());
        Self {
            question: trim(&self.question).to_owned(),
            options: options.filter(|o| !o.is_empty()).collect(),
            allow_multiple: self.allow_multiple,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingText {
    /// With a U+FFFC where each mention goes.
    pub body: String,
    pub ranges: Vec<BodyRange>,
    pub files: Vec<OutgoingFile>,
    /// Only where [`super::Feature::CustomEmojiDelivery`] is there.
    pub custom_emoji: Vec<OutgoingEmoji>,
    /// Its address is in `body`.
    pub preview: Option<OutgoingPreview>,
}

/// A message is one of these: Signal has no sticker with text, or poll with a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutgoingContent {
    Text(OutgoingText),
    Sticker(StickerContent),
    Poll(OutgoingPoll),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendInput {
    pub chat: ConversationId,
    pub content: OutgoingContent,
    /// Not with a poll.
    pub quote: Option<Quote>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SendResult {
    pub sent_at: Millis,
    /// The files as they were sent, if the backend says.
    pub attachments: Option<Vec<Attachment>>,
    pub preview: Option<LinkPreview>,
    /// Who did not get it. The message still counts as sent.
    pub failures: Vec<RecipientFailure>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipientFailure {
    pub recipient: ContactId,
    pub reason: FailureReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FailureReason {
    Unregistered,
    UntrustedIdentity,
    RateLimited,
    Network,
    Unknown,
}

/// The edit replaces the whole message for whoever gets it, so its quote and preview are repeated
/// here or lost. Files are not: Signal's apps keep the original's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditInput {
    pub chat: ConversationId,
    /// Of the original, also when it was edited before.
    pub target_sent_at: Millis,
    pub body: String,
    pub ranges: Vec<BodyRange>,
    pub quote: Option<Quote>,
    pub custom_emoji: Vec<OutgoingEmoji>,
    pub preview: Option<OutgoingPreview>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditResult {
    pub sent_at: Millis,
    /// As it was sent, for our own copy.
    pub preview: Option<LinkPreview>,
}

/// How Signal names a message.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MessageRef {
    pub author: ContactId,
    pub sent_at: Millis,
}

impl MessageRef {
    pub fn to(message: &Message) -> Self {
        Self {
            author: message.author_id.clone(),
            sent_at: message.sent_at,
        }
    }

    pub fn id(&self) -> MessageId {
        MessageId::new(&self.author, self.sent_at)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactInput {
    pub chat: ConversationId,
    pub target: MessageRef,
    pub emoji: String,
    pub remove: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinInput {
    pub chat: ConversationId,
    pub target: MessageRef,
    pub pin: bool,
    /// `None`: until it is unpinned.
    pub seconds: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollVoteInput {
    pub chat: ConversationId,
    pub poll: MessageRef,
    /// All we choose now; none takes the vote back.
    pub options: Vec<usize>,
    /// One more than our last vote's, so that receivers keep the newest.
    pub vote_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RequestAnswer {
    /// Shares the user's profile with them from now on.
    Accept,
    /// For a group this also leaves it.
    Delete,
}

/// Changes to a group, all made at once. Adding someone who asked to join lets them in; removing
/// them, or someone invited, turns that down.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupChange {
    pub title: Option<String>,
    pub description: Option<String>,
    /// signal-cli can set a photo but not remove one.
    pub avatar: Option<Media>,
    pub add_members: Vec<ContactId>,
    pub remove_members: Vec<ContactId>,
    pub add_admins: Vec<ContactId>,
    pub remove_admins: Vec<ContactId>,
    pub link: Option<GroupLinkMode>,
    /// The old link stops working.
    pub reset_link: bool,
    pub who_adds_members: Option<GroupPermission>,
    pub who_edits_details: Option<GroupPermission>,
    pub who_sends: Option<GroupPermission>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewGroup {
    pub title: String,
    /// Everyone but us.
    pub members: Vec<ContactId>,
    pub avatar: Option<Media>,
}

/// How far a person's key is trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IdentityTrust {
    /// The user compared the safety number.
    Verified,
    Default,
    /// A new key: messages to them wait until the user accepts it.
    Untrusted,
}

/// Never logged.
#[derive(Clone, PartialEq, Eq)]
pub struct SafetyNumber {
    /// Twelve groups of five digits, with spaces between.
    pub digits: String,
    /// What a phone's scanner reads.
    pub qr: Option<Vec<u8>>,
    pub trust: IdentityTrust,
}

impl fmt::Debug for SafetyNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SafetyNumber({:?})", self.trust)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryQuery {
    /// The oldest message we have; the page ends before it. `None`: the newest page.
    pub before: Option<HistoryBoundary>,
    pub limit: usize,
}

/// The cursor counts if there is one, then the id, then the time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryBoundary {
    pub cursor: Option<String>,
    pub id: MessageId,
    pub sent_at: Millis,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryPage {
    /// Oldest first, in the backend's order.
    pub messages: Vec<Message>,
    pub has_more_before: bool,
    /// The send time of the last message read, on the newest page of a backend that knows.
    pub read_up_to: Option<Millis>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveState {
    pub id: MessageId,
    pub expires_at: Option<Millis>,
    pub unavailable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    /// `id` is the one their messages will come with, so the chat never splits in two.
    Found {
        id: ContactId,
        number: Option<String>,
        username: Option<String>,
        name: Option<String>,
    },
    NotRegistered,
    RateLimited,
}

/// The phone's privacy settings. `None`: it has not told this computer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhonePrivacy {
    pub read_receipts: Option<bool>,
    pub typing_indicators: Option<bool>,
    pub link_previews: Option<bool>,
    pub sealed_sender_indicators: Option<bool>,
}

/// `None` leaves a setting as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhonePrivacyChange {
    pub read_receipts: Option<bool>,
    pub typing_indicators: Option<bool>,
    pub link_previews: Option<bool>,
}

/// The user's own profile as edited. An empty text clears it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileUpdate {
    pub given_name: String,
    pub family_name: String,
    pub about: String,
    pub about_emoji: String,
    pub avatar: AvatarChange,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AvatarChange {
    Keep,
    Remove,
    /// Cropped and shrunk already.
    Set(Media),
}

/// The pack's key is never here: it stays with the transport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StickerPack {
    pub id: String,
    pub title: String,
    pub author: String,
    pub cover: PackSticker,
    pub stickers: Vec<PackSticker>,
    pub installed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackSticker {
    pub id: u32,
    /// The author's emoji for it, maybe empty.
    pub emoji: String,
    /// Only the demo has it at once.
    pub image: Option<Media>,
}

/// What telling others about reading did. No ids, so it can be logged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadSummary {
    pub receipt: ReceiptOutcome,
    pub sync: SyncOutcome,
    /// Some calls failed while others went through.
    pub failure: Option<PartialFailure>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReceiptOutcome {
    NoneSent,
    Success,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncOutcome {
    NoneSent,
    /// This signal-cli does not say.
    Unreported,
    Success,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartialFailure {
    pub first: Error,
    pub failed: usize,
    pub of: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Linked {
    pub account: ContactId,
    /// The phone's history did not come over, and why.
    pub history_warning: Option<String>,
}
