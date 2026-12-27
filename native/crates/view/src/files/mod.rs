//! The files of a message: what is there of each, and what it says meanwhile.

mod emoji;
mod fetch;
mod sticker;
mod viewer;
mod words;

use std::fmt;
use std::rc::Rc;

use snowdrop_core::backend::MessageRef;
use snowdrop_domain::Message;
use snowdrop_domain::attachments::{AttachmentKind, attachment_kind};
use snowdrop_domain::ids::{ContactId, ConversationId};
use snowdrop_domain::message::Attachment;
use snowdrop_domain::message_requests::MessageRequestState;

use crate::look::Look;

pub use emoji::{EmojiPictures, EmojiText, Written};
pub use fetch::{ANSWER_WITHIN, File, FileState, Files};
pub use sticker::{Sticker, StickerPicture, StickerState, sticker_label};
pub use viewer::{Frame, OnceGone, Viewer, Viewing};
pub use words::{Failure, FileSays, Offer, title as file_title};

/// The most pictures of one message that are shown in the chat.
const GRID: usize = 4;

/// What a picture alone in its message is fitted into, and what stands in for an unknown size.
const LARGEST: (u32, u32) = (400, 320);
const UNKNOWN: (u32, u32) = (320, 240);
const SMALLEST: u32 = 48;

/// The files of one message.
#[derive(Clone, PartialEq, Eq)]
pub struct Attached {
    pub chat: ConversationId,
    pub message: MessageRef,
    pub files: Rc<[Attachment]>,
    /// The message is on its way.
    pub pending: bool,
    /// They are someone else's, in a message request or a blocked chat.
    pub held: bool,
}

// It has names of files.
impl fmt::Debug for Attached {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Attached({})", self.files.len())
    }
}

/// Whether a file waits for the user: it is someone else's, in a chat that was not accepted.
pub(crate) fn is_held(look: &Look<'_>, chat: &ConversationId, author: &ContactId) -> bool {
    look.session.self_id() != Some(author)
        && look.request_state(chat) != MessageRequestState::Accepted
}

impl Attached {
    pub(crate) fn of(look: &Look<'_>, message: &Message, pending: bool) -> Option<Self> {
        (!message.attachments.is_empty()).then(|| Self {
            chat: message.conversation_id.clone(),
            message: MessageRef::to(message),
            files: message.attachments.as_slice().into(),
            pending,
            held: is_held(look, &message.conversation_id, &message.author_id),
        })
    }

    /// Its pictures and videos.
    pub fn media(&self) -> impl Iterator<Item = &Attachment> {
        self.files.iter().filter(|file| is_media(file))
    }

    /// Those with a place in the chat, and how many have none.
    pub fn grid(&self) -> (Vec<&Attachment>, usize) {
        let mut shown: Vec<_> = self.media().collect();
        let more = shown.len().saturating_sub(GRID);
        shown.truncate(GRID);
        (shown, more)
    }

    /// Whether `now` is this message once it went out: the same files, known by other names.
    pub fn is_sent_as(&self, now: &Self) -> bool {
        let kinds = |all: &Self| -> Vec<String> {
            let kinds = all.files.iter().map(|file| file.content_type.clone());
            kinds.collect()
        };
        self.pending && !now.pending && kinds(self) == kinds(now)
    }

    /// The files that get a line of their own.
    pub fn cards(&self) -> impl Iterator<Item = &Attachment> {
        self.files.iter().filter(|file| !is_media(file))
    }
}

pub fn is_media(file: &Attachment) -> bool {
    matches!(
        attachment_kind(file),
        AttachmentKind::Image | AttachmentKind::Video
    )
}

/// How large a picture alone in its message is shown, in px of the design: in its own proportions
/// and never enlarged. It is known before the picture is there, so that nothing moves.
pub fn fitted(file: &Attachment) -> (u32, u32) {
    fitted_into(file, LARGEST)
}

pub(crate) fn fitted_into(file: &Attachment, largest: (u32, u32)) -> (u32, u32) {
    let sides = file.width.zip(file.height);
    let Some((width, height)) = sides.filter(|(w, h)| *w > 0 && *h > 0) else {
        return (largest.0.min(UNKNOWN.0), largest.1.min(UNKNOWN.1));
    };
    let (width, height) = (f64::from(width), f64::from(height));
    let scale = (f64::from(largest.0) / width)
        .min(f64::from(largest.1) / height)
        .min(1.0);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "at most `largest`"
    )]
    let side = |side: f64| ((side * scale).round() as u32).max(SMALLEST);
    (side(width), side(height))
}
