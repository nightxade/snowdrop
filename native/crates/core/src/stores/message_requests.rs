//! Whether a chat is a message request, read from the stores that hold the facts for it. The rules
//! are in [`snowdrop_domain::message_requests`].

use std::collections::HashMap;

use snowdrop_domain::contact::Contact;
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::message_requests::{MessageRequestState, RequestFacts, message_request_state};
use snowdrop_domain::{ContactId, ConversationId, Message};

use super::contacts::Contacts;
use super::conversations::Conversations;
use super::local::Local;

/// `Accepted` for a chat not known: there is nothing of it on screen to withhold.
pub fn request_state(
    conversations: &Conversations,
    contacts: &Contacts,
    local: &Local,
    self_id: Option<&ContactId>,
    chat: &ConversationId,
) -> MessageRequestState {
    let Some(conversation) = conversations.get(chat) else {
        return MessageRequestState::Accepted;
    };
    let contact =
        |id: &str| -> Option<&Contact> { contacts.get(&ContactId::from(id)).map(AsRef::as_ref) };
    let facts = RequestFacts {
        self_id,
        contact: &contact,
        accepted_here: local.accepted_here(chat),
    };
    message_request_state(conversation, &facts)
}

/// A chat with a message of the user's own is accepted, wherever it was sent from: here, on the
/// phone, or before. The time taken is when the first such message was sent, not now, so that a
/// block or delete made on the phone after it still counts as newer.
pub fn accept_for_outgoing<'a>(
    local: &mut Local,
    self_id: Option<&ContactId>,
    messages: impl IntoIterator<Item = &'a Message>,
) {
    let Some(me) = self_id else { return };
    let mut earliest = HashMap::new();
    let mut order = Vec::new();
    for m in messages {
        if m.author_id != *me
            || m.kind != MessageKind::Normal
            || local.accepted_here(&m.conversation_id)
        {
            continue;
        }
        let at = earliest.entry(&m.conversation_id).or_insert_with(|| {
            order.push(&m.conversation_id);
            m.sent_at
        });
        *at = m.sent_at.min(*at);
    }
    for chat in order {
        local.mark_accepted(chat, earliest[chat]);
    }
}
