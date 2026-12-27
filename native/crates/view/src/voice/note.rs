//! A voice note in its chat, and the one after it.

use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::MessageRef;
use snowdrop_domain::attachments::is_voice_note;
use snowdrop_domain::message::Attachment;
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_history::From;

/// Messages read at once while the next note is looked for in the history, and how often. A chat
/// without one for that long just falls silent.
const PAGE: usize = 50;
const PAGES: usize = 10;

#[derive(Clone, PartialEq, Eq)]
pub struct VoiceNote {
    pub chat: ConversationId,
    pub id: MessageId,
    pub message: MessageRef,
    pub file: Attachment,
}

// It says who spoke to whom.
impl fmt::Debug for VoiceNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoiceNote").finish_non_exhaustive()
    }
}

impl VoiceNote {
    fn in_message(message: &Message) -> Option<Self> {
        let file = message.attachments.iter().find(|file| is_voice_note(file));
        let file = file.filter(|_| !message.deleted)?;
        Some(Self {
            chat: message.conversation_id.clone(),
            id: message.id.clone(),
            message: MessageRef::to(message),
            file: file.clone(),
        })
    }

    pub fn is(&self, other: &Self) -> bool {
        self.id == other.id && self.file.id == other.file.id
    }

    /// Under what it is remembered that the user has played it.
    pub(super) fn played_key(&self) -> String {
        format!("{}\0{}", self.message.author, self.message.sent_at)
    }

    /// The next message with one, whatever is between.
    pub(super) async fn next(self: Rc<Self>, app: Rc<Snowdrop>) -> Option<Self> {
        {
            let messages = app.stores.messages.get();
            let window = messages.window(&self.chat);
            let window = window.filter(|window| window.message(&self.id).is_some());
            if let Some(window) = window {
                let after = window.messages().iter().skip_while(|m| m.id != self.id);
                let next = after.skip(1).find_map(|message| Self::in_message(message));
                if next.is_some() || window.at_present {
                    return next;
                }
            }
        }
        // It was scrolled far away, or the next one is not loaded.
        let archive = &app.app().archive;
        let id = self.id.clone();
        let here = archive.run(move |h| h.get(&id)).await.ok()??;
        let mut last = here.seq?;
        for _ in 0..PAGES {
            let (chat, from) = (self.chat.clone(), From::After(last));
            let page = archive.run(move |h| h.page(&chat, from, PAGE)).await.ok()?;
            let next = page.iter().find_map(Self::in_message);
            if next.is_some() || page.len() < PAGE {
                return next;
            }
            last = page.last()?.seq?;
        }
        None
    }
}
