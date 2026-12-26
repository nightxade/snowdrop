//! What a backend reports.

use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{ConnectionStatus, Conversation};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{BodyRange, LinkPreview, Message, Reaction};
use snowdrop_domain::{ContactId, ConversationId};

use super::MessageRef;

/// `server_at` is when Signal's server got it, where the transport says: a clock nobody's computer
/// can get wrong.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Status(ConnectionStatus),
    FeaturesChanged,
    /// The server no longer takes this computer's account. Not sent while connecting.
    AccountRefused,
    /// From someone else, or from another of our devices.
    Message {
        message: Box<Message>,
        server_at: Option<Millis>,
    },
    Edited(Box<Edited>),
    Deleted {
        chat: ConversationId,
        target: MessageRef,
        /// An admin who is not the author.
        by_admin: Option<ContactId>,
    },
    Pinned {
        chat: ConversationId,
        target: MessageRef,
        pinned: bool,
        by: ContactId,
        /// Tells its line in the chat from others.
        at: Millis,
    },
    Reaction {
        chat: ConversationId,
        target: MessageRef,
        reaction: Reaction,
        remove: bool,
        server_at: Option<Millis>,
    },
    PollVote {
        chat: ConversationId,
        target: MessageRef,
        vote: snowdrop_domain::message::PollVote,
        server_at: Option<Millis>,
    },
    /// Only counts from the poll's author, who is `target.author`.
    PollEnded {
        chat: ConversationId,
        target: MessageRef,
        at: Millis,
        server_at: Option<Millis>,
    },
    /// About messages of ours.
    Receipt {
        from: ContactId,
        sent_ats: Vec<Millis>,
        kind: ReceiptKind,
    },
    Typing {
        chat: ConversationId,
        who: ContactId,
        typing: bool,
    },
    /// We read these on another device. Signal does not say in which chat.
    ReadElsewhere {
        messages: Vec<MessageRef>,
        at: Option<Millis>,
    },
    /// Done on the phone: nothing is sent back.
    RequestAnswered {
        chat: ConversationId,
        /// The same person by number, when the answer named both and this is another chat.
        also_known_as: Option<ConversationId>,
        answer: PhoneAnswer,
        at: Millis,
    },
    IdentityMarked {
        contact: ContactId,
        verified: bool,
        at: Millis,
    },
    DeletedForMe(Box<DeletedForMe>),
    ConversationUpdated(Box<Conversation>),
    ContactUpdated(Box<Contact>),
    /// Messages that waited on the server are arriving. Only with
    /// [`super::Feature::CatchingUpSignal`].
    CatchingUp(Option<u64>),
    /// They have all arrived. The number is that of the catch-up it ends.
    CaughtUp(Option<u64>),
    PhonePrivacyChanged,
    /// All events so far belong to this position; see [`super::ChatBackend::acknowledge`].
    Checkpoint(String),
    /// The phone answered [`super::ChatBackend::request_backfill`].
    Backfill {
        target: MessageRef,
        status: crate::stores::session::BackfillStatus,
        ids: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edited {
    pub chat: ConversationId,
    pub target: MessageRef,
    pub body: String,
    pub ranges: Vec<BodyRange>,
    pub edited_at: Millis,
    pub server_at: Option<Millis>,
    /// In place of what the original had.
    pub previews: Vec<LinkPreview>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReceiptKind {
    Delivered,
    Read,
    Viewed,
}

/// What the user did on the phone with someone's first message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PhoneAnswer {
    Accept,
    UnblockAndAccept,
    Delete,
    Block,
    BlockAndDelete,
    Spam,
    BlockAndSpam,
}

/// "Delete for me" on another of our devices.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeletedForMe {
    pub messages: Vec<(ConversationId, MessageRef)>,
    pub chats: Vec<ClearedChat>,
    pub attachments: Vec<DeletedAttachment>,
    pub server_at: Option<Millis>,
}

/// A chat cleared there. Everything up to the newest of the named messages goes; if none of them is
/// here, nothing does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClearedChat {
    pub chat: ConversationId,
    pub newest: Vec<MessageRef>,
    /// The newest that don't disappear: used when none of `newest` is here.
    pub newest_lasting: Vec<MessageRef>,
    /// The chat itself was deleted, so its system lines go too, unless a real message is left.
    pub whole: bool,
}

/// One file of a message, named by whichever of these the phone gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletedAttachment {
    pub chat: ConversationId,
    pub message: MessageRef,
    pub client_uuid: Option<String>,
    /// Of the encrypted file.
    pub digest: Option<String>,
    pub plaintext_hash: Option<String>,
}
