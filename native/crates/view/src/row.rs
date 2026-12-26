//! One chat in the sidebar.

use std::fmt;
use std::rc::Rc;

use snowdrop_core::stores::typing::describe_typers;
use snowdrop_core::stores::views::attention_of;
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_domain::summary::{PollIcon, message_summary};
use snowdrop_domain::text::is_space;
use snowdrop_domain::{ContactId, ConversationId, Message};

use crate::face::Face;
use crate::hold::Hold;
use crate::look::Look;

/// In place of the last message while old ones still arrive.
const CATCHING_UP: &str = "Loading…";

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts, not states"
)]
#[derive(Clone, PartialEq, Eq)]
pub struct ChatRow {
    pub chat: ConversationId,
    pub kind: ConversationKind,
    pub title: String,
    pub face: Face,
    pub unread: bool,
    pub mentions: u32,
    pub muted: bool,
    pub pinned: bool,
    pub archived: bool,
    pub request: MessageRequestState,
    /// The line says who is typing.
    pub typing: bool,
    pub line: String,
}

impl fmt::Debug for ChatRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChatRow").finish_non_exhaustive()
    }
}

impl ChatRow {
    pub(crate) fn of(look: &Look<'_>, hold: &Hold, chat: &ConversationId) -> Option<Self> {
        let conversation = look.conversations.get(chat)?;
        let local = look.organisation(chat);
        let muted = look.is_muted(chat);
        let marks = attention_of(hold.unread(look, chat), muted, local.marked_unread);
        let request = look.request_state(chat);
        let group = conversation.kind == ConversationKind::Group;
        // A stranger is not shown to be typing, and what they wrote is not shown either.
        let (typing, line) = match request {
            MessageRequestState::Request => (false, "Message request".to_owned()),
            MessageRequestState::Blocked => (false, "Blocked".to_owned()),
            MessageRequestState::Accepted => match typing_line(look, chat, group) {
                Some(line) => (true, line),
                None => (false, last_line(look, chat, group)),
            },
        };
        Some(Self {
            chat: chat.clone(),
            kind: conversation.kind,
            title: conversation.title.clone(),
            face: Face::of_chat(look, conversation),
            unread: marks.has_unread,
            mentions: marks.mentions,
            muted,
            pinned: local.pinned,
            archived: local.archived,
            request,
            typing,
            line,
        })
    }

    /// What a screen reader says for the row.
    pub fn label(&self) -> String {
        let request = match self.request {
            MessageRequestState::Accepted => None,
            MessageRequestState::Request => Some("message request"),
            MessageRequestState::Blocked => Some("blocked"),
        };
        let unread = unread_label(self.unread, self.mentions);
        [
            Some(self.title.as_str()),
            request,
            unread.as_deref(),
            self.muted.then_some("muted"),
            self.pinned.then_some("pinned"),
        ]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
    }
}

/// "2 mentions", or "unread".
pub(crate) fn unread_label(unread: bool, mentions: u32) -> Option<String> {
    match mentions {
        0 => unread.then(|| "unread".to_owned()),
        1 => Some("1 mention".to_owned()),
        many => Some(format!("{many} mentions")),
    }
}

fn typing_line(look: &Look<'_>, chat: &ConversationId, group: bool) -> Option<String> {
    let mut others = look.typing.who(chat);
    others.retain(|who| Some(who) != look.session.self_id());
    if others.is_empty() {
        None
    } else if group {
        let first = |who| look.name(who).split(' ').next().unwrap_or_default();
        describe_typers(&others.iter().map(first).collect::<Vec<_>>())
    } else {
        Some("typing…".to_owned())
    }
}

fn last_line(look: &Look<'_>, chat: &ConversationId, group: bool) -> String {
    if look.session.is_catching_up() {
        return CATCHING_UP.to_owned();
    }
    let last: Option<&Rc<Message>> = look.conversations.last_message(chat);
    last.map_or_else(String::new, |last| preview(look, last, group))
}

/// "You: sounds good", "Mira: Photo", "Message deleted".
fn preview(look: &Look<'_>, message: &Message, group: bool) -> String {
    if message.kind == MessageKind::System {
        return message.system_text.clone().unwrap_or_default();
    }
    let text = if message.deleted {
        "Message deleted".to_owned()
    } else {
        let name = |who: &ContactId| look.name(who).to_owned();
        message_summary(message, &name, PollIcon::Shown)
    };
    let author = &message.author_id;
    if Some(author) == look.session.self_id() {
        format!("You: {text}")
    } else if group {
        let first = look.name(author).split(is_space).next().unwrap_or_default();
        format!("{first}: {text}")
    } else {
        text
    }
}
