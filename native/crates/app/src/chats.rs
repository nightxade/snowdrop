//! Chats that the user starts.

use std::rc::Rc;

use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::{ContactId, ConversationId};

use crate::Snowdrop;

impl Snowdrop {
    /// The chat with a contact, which begins now if there is none. It is not opened. `None` for
    /// someone who is not known.
    pub fn chat_with(&self, who: &ContactId) -> Option<ConversationId> {
        let chat = ConversationId::direct(who);
        let stores = &self.stores;
        if stores.conversations.get().get(&chat).is_some() {
            return Some(chat);
        }
        let me = self.app.self_id()?;
        let is_me = me == *who;
        let known: Option<Rc<Contact>> = stores.contacts.get().get(who).cloned();
        let title = if is_me {
            "Note to Self".to_owned()
        } else {
            known?.name.clone()
        };
        let mut begun = Conversation::direct(&me, who, title);
        if is_me {
            begun.member_ids.truncate(1);
        }
        stores.conversations.update(|c| c.upsert(begun));
        // The user's own move, not someone writing to them: no request to answer.
        let now = self.app.runtime.now();
        stores.local.update(|l| l.mark_accepted(&chat, now));
        Some(chat)
    }
}
