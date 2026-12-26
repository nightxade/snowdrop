//! A line the user's own action writes into a chat ("You ended the poll"): stored, shown and made
//! the chat's latest. It is local, never moves a chat up the list, and never changes what is
//! unread: writing one neither reads the chat (which would send receipts) nor leaves it unread.

use std::rc::Rc;

use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{MessageKind, MessageStatus, SystemAction};
use snowdrop_domain::message_ops::merge_duplicate;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};

use super::App;
use crate::error::Result;

#[derive(Debug)]
pub struct SystemLine {
    pub chat: ConversationId,
    pub author: ContactId,
    pub text: String,
    /// Keeps the ids of different kinds of line apart.
    pub tag: String,
    pub action: Option<SystemAction>,
    /// Never the sidebar preview.
    pub previewless: bool,
    /// When it happened, if not now (an answer given on another device). The id comes from it, so
    /// a replay writes the same line and not a second one.
    pub at: Option<Millis>,
}

impl SystemLine {
    pub fn new(
        chat: ConversationId,
        author: ContactId,
        text: String,
        tag: impl Into<String>,
    ) -> Self {
        Self {
            chat,
            author,
            text,
            tag: tag.into(),
            action: None,
            previewless: false,
            at: None,
        }
    }
}

/// Writes the line, dated at this call.
pub fn add_local_system_line(
    app: &Rc<App>,
    line: SystemLine,
) -> impl Future<Output = Result<()>> + use<> {
    let app = Rc::clone(app);
    let now = app.runtime.now();
    let at = line.at.unwrap_or(now);
    let draft = Message {
        id: MessageId::system(&line.author, at, &line.tag),
        received_at: now,
        status: MessageStatus::Sent,
        kind: MessageKind::System,
        system_text: Some(line.text),
        system_action: line.action,
        previewless: line.previewless,
        ..Message::new(line.chat, line.author, at)
    };
    async move {
        let stored = app
            .archive
            .run(move |history| history.upsert(draft, merge_duplicate))
            .await?
            .message;
        app.stores
            .messages
            .update(|m| m.append_live(stored.clone()));
        app.stores
            .conversations
            .update(|c| c.note_latest(Rc::new(stored)));
        Ok(())
    }
}
