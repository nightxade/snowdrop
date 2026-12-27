//! What a message is.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::{ContactId, ConversationId, MessageId, Millis, Seq};

/// Signal's own text styles, so formatting survives the round trip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextStyle {
    Bold,
    Italic,
    Strikethrough,
    Monospace,
    Spoiler,
}

impl TextStyle {
    pub const ALL: [Self; 5] = [
        Self::Bold,
        Self::Italic,
        Self::Strikethrough,
        Self::Monospace,
        Self::Spoiler,
    ];
}

/// A styled or mentioning part of a body, in UTF-16 units. It may come from the network, so it can
/// lie outside the body: read it through [`crate::segments`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyRange {
    pub start: i64,
    pub length: i64,
    #[serde(flatten)]
    pub kind: RangeKind,
}

impl BodyRange {
    pub fn end(&self) -> i64 {
        self.start.saturating_add(self.length)
    }

    pub fn mention(&self) -> Option<&ContactId> {
        match &self.kind {
            RangeKind::Mention(id) => Some(id),
            RangeKind::Style(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RangeKind {
    #[serde(rename = "style")]
    Style(TextStyle),
    #[serde(rename = "mentionId")]
    Mention(ContactId),
}

/// Most ranges kept per message. A real one has a handful; this bounds a hostile one.
pub const MAX_BODY_RANGES: usize = 500;

/// Signal puts this in the body where a mention goes.
pub const MENTION_PLACEHOLDER: char = '\u{fffc}';

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reaction {
    pub emoji: String,
    pub author_id: ContactId,
    pub at: Millis,
}

/// A reaction taken back, and when: an older copy of the message must not bring it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReactionRemoval {
    pub author_id: ContactId,
    pub at: Millis,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Attachment {
    pub id: String,
    pub content_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Where it can be shown from without asking the backend.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blurhash: Option<String>,
    /// The sender marked it as a voice note.
    #[serde(skip_serializing_if = "is_false")]
    pub voice_note: bool,
    /// A full-quality copy, as sent, is in the message store and `url` is only the preview.
    #[serde(skip_serializing_if = "is_false")]
    pub original: bool,
    /// With `digest`, what "delete for me" on another device names this attachment by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_uuid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}

/// A custom emoji the sender delivered with this message: the `:name:` in the body and its image.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomEmojiDelivery {
    pub name: String,
    pub attachment: Attachment,
}

/// A custom emoji of the user's own message, and the key its image is stored under.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentCustomEmoji {
    pub name: String,
    pub image: String,
}

/// A link preview made by the sender. Whoever receives it never contacts `url`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkPreview {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<Attachment>,
}

/// A sticker. The pack's key stays inside signal-cli.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StickerContent {
    pub pack_id: String,
    pub sticker_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The history archive's own copy of the image, for when the pack can't be had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_attachment: Option<Attachment>,
}

/// One voter's answer to a poll.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PollVote {
    pub voter_id: ContactId,
    /// Which options; none is a vote taken back.
    pub option_indexes: Vec<usize>,
    /// One higher each time the voter changes their answer: the highest wins, however they arrive.
    pub vote_count: u32,
    /// Decides only between equal counts.
    pub at: Millis,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PollContent {
    pub question: String,
    pub options: Vec<String>,
    pub allow_multiple: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub ended: bool,
    /// When it was ended: a vote sent before then still counts if it arrives later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Millis>,
    /// One per voter, in the order first seen.
    pub votes: Vec<PollVote>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Quote {
    pub author_id: ContactId,
    pub sent_at: Millis,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranges: Option<Vec<BodyRange>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<QuotedAttachment>>,
    /// Set when a sticker is quoted. Local: the wire has no such thing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sticker: Option<QuotedSticker>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotedAttachment {
    pub content_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuotedSticker {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
}

/// How far an outgoing message got. For someone else's message it is `Read` and means nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageStatus {
    Pending,
    Sent,
    Delivered,
    Read,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageKind {
    Normal,
    System,
}

/// The button on a system line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum SystemAction {
    SafetyNumber { contact_id: ContactId },
    GoToMessage { message_id: MessageId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReceiptStatus {
    Delivered,
    Read,
}

/// The furthest receipt one recipient sent. `at` is when this device learned of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipientReceipt {
    pub status: ReceiptStatus,
    pub at: Millis,
}

pub type Receipts = BTreeMap<ContactId, RecipientReceipt>;

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts, not states"
)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: MessageId,
    pub conversation_id: ConversationId,
    pub author_id: ContactId,
    /// The sender's clock: identity, never order.
    pub sent_at: Millis,
    /// When this device received or sent it.
    pub received_at: Millis,
    /// Arrival order, given by the repository: what the timeline and unread state go by, so a
    /// sender's wrong clock can't bury a message. Absent until stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<Seq>,
    pub body: String,
    pub ranges: Vec<BodyRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<Quote>,
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previews: Option<Vec<LinkPreview>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_emoji: Option<Vec<CustomEmojiDelivery>>,
    /// Files downloaded for this message that nothing shows; kept so they go when it goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unshown_attachment_ids: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_emoji: Option<Vec<SentCustomEmoji>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sticker: Option<StickerContent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll: Option<PollContent>,
    pub reactions: Vec<Reaction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reaction_removals: Option<Vec<ReactionRemoval>>,
    /// The archive says the phone had not read it. Not stored.
    #[serde(default, skip_serializing_if = "is_false")]
    pub phone_unread: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
    /// Who deleted it, when that was an admin rather than the author.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_by: Option<ContactId>,
    /// When a disappearing message goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Millis>,
    /// How long it lives once read, for a timer that has not started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_after_read_ms: Option<Millis>,
    /// Where it is in the backend's history archive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_cursor: Option<String>,
    pub status: MessageStatus,
    pub kind: MessageKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_action: Option<SystemAction>,
    /// `Some(false)` is "unpinned here", which a second copy of the message must not undo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    /// A system line that never stands as the chat's preview.
    #[serde(default, skip_serializing_if = "is_false")]
    pub previewless: bool,
    /// Sent as view-once: only a note to open it on the phone.
    #[serde(default, skip_serializing_if = "is_false")]
    pub view_once: bool,
    /// Who a group send failed for; the status stays `Sent`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_recipients: Option<Vec<ContactId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<String>,
    /// The send timed out and may have gone out, so sending again could deliver it twice.
    #[serde(default, skip_serializing_if = "is_false")]
    pub send_unconfirmed: bool,
    /// Its send is with the backend. Still set after a restart: it was cut off.
    #[serde(default, skip_serializing_if = "is_false")]
    pub send_started: bool,
    /// Whose changed safety number stopped this send.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_by_identity: Option<Vec<ContactId>>,
    /// Each recipient's own receipt; `status` is the furthest of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipts: Option<Receipts>,
    /// Kept after the send, so the row stays the same row when its id changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonce: Option<String>,
}

impl Message {
    /// An empty message from someone else, received as it was sent.
    pub fn new(conversation_id: ConversationId, author_id: ContactId, sent_at: Millis) -> Self {
        Self {
            id: MessageId::new(&author_id, sent_at),
            conversation_id,
            author_id,
            sent_at,
            received_at: sent_at,
            seq: None,
            body: String::new(),
            ranges: Vec::new(),
            quote: None,
            attachments: Vec::new(),
            previews: None,
            custom_emoji: None,
            unshown_attachment_ids: None,
            sent_emoji: None,
            sticker: None,
            poll: None,
            reactions: Vec::new(),
            reaction_removals: None,
            phone_unread: false,
            edits: None,
            edited_at: None,
            deleted: false,
            deleted_by: None,
            expires_at: None,
            expires_after_read_ms: None,
            history_cursor: None,
            status: MessageStatus::Read,
            kind: MessageKind::Normal,
            system_text: None,
            system_action: None,
            pinned: None,
            previewless: false,
            view_once: false,
            failed_recipients: None,
            failure_reason: None,
            send_unconfirmed: false,
            send_started: false,
            blocked_by_identity: None,
            receipts: None,
            nonce: None,
        }
    }

    /// Takes over what only another copy of the same message knows, such as that it was deleted.
    pub fn fill_from(&mut self, copy: &Self) {
        // Every field by name: a new one has to be put on a list.
        macro_rules! fill {
            (always here: $($own:ident)*; if known: $($known:ident)*; if set: $($set:ident)*) => {
                let Self { $($own: _,)* $($known,)* $($set,)* } = copy;
                $(if self.$known.is_none() {
                    self.$known.clone_from($known);
                })*
                $(self.$set |= *$set;)*
            };
        }
        fill! {
            always here: id conversation_id author_id sent_at received_at body ranges attachments
                reactions status kind;
            if known: seq quote previews custom_emoji unshown_attachment_ids sent_emoji sticker
                poll reaction_removals edits edited_at deleted_by expires_at expires_after_read_ms
                history_cursor system_text system_action pinned failed_recipients failure_reason
                blocked_by_identity receipts nonce;
            if set: phone_unread deleted previewless view_once send_unconfirmed send_started
        }
    }
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde calls it with a reference"
)]
pub(crate) fn is_false(value: &bool) -> bool {
    !value
}
