//! The stores, borrowed for one look at all of them together.

use std::cell::Ref;

use snowdrop_core::services::Stores;
use snowdrop_core::stores::contacts::Contacts;
use snowdrop_core::stores::conversations::{Conversations, is_muted};
use snowdrop_core::stores::local::Local;
use snowdrop_core::stores::message_requests::request_state;
use snowdrop_core::stores::session::Session;
use snowdrop_core::stores::settings::Settings;
use snowdrop_core::stores::spaces::{Spaces, SpacesData};
use snowdrop_core::stores::typing::Typing;
use snowdrop_core::stores::views::Organisation;
use snowdrop_core::{Runtime, Store};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::{ConversationKind, Millis};
use snowdrop_domain::message_actions::send_refusal;
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_domain::{ContactId, ConversationId};

pub(crate) struct Look<'a> {
    pub conversations: Ref<'a, Conversations>,
    pub contacts: Ref<'a, Contacts>,
    pub local: Ref<'a, Local>,
    pub session: Ref<'a, Session>,
    pub typing: Ref<'a, Typing>,
    pub settings: Ref<'a, Settings>,
    pub spaces: Ref<'a, SpacesData>,
    pub now: Millis,
}

impl<'a> Look<'a> {
    pub fn at(runtime: &Runtime, stores: &'a Stores, spaces: &'a Store<Spaces>) -> Self {
        Self {
            conversations: stores.conversations.get(),
            contacts: stores.contacts.get(),
            local: stores.local.get(),
            session: stores.session.get(),
            typing: stores.typing.get(),
            settings: stores.settings.get(),
            spaces: Ref::map(spaces.get(), Spaces::data),
            now: runtime.now(),
        }
    }

    pub fn organisation(&self, chat: &ConversationId) -> Organisation {
        Organisation::of(self.local.conversation(chat))
    }

    /// Muted itself, or in a muted space.
    pub fn is_muted(&self, chat: &ConversationId) -> bool {
        self.spaces.in_muted_space(chat) || is_muted(self.organisation(chat).muted, self.now)
    }

    pub fn request_state(&self, chat: &ConversationId) -> MessageRequestState {
        request_state(
            &self.conversations,
            &self.contacts,
            &self.local,
            self.session.self_id(),
            chat,
        )
    }

    /// Whether anything can be sent into the chat.
    pub fn can_send(&self, chat: &ConversationId) -> bool {
        let contact = |id: &str| self.contacts.get(&id.into()).map(AsRef::as_ref);
        let chat = self.conversations.get(chat).map(AsRef::as_ref);
        send_refusal(chat, &contact, self.session.self_id()).is_none()
    }

    pub fn name(&self, who: &ContactId) -> &str {
        self.contacts.get(who).map_or("Someone", |c| &c.name)
    }

    /// The other person of a direct chat, or the user in the chat with themselves.
    pub fn peer(&self, chat: &Conversation) -> Option<&Contact> {
        if chat.kind != ConversationKind::Direct {
            return None;
        }
        let me = self.session.self_id();
        let mut members = chat.member_ids.iter();
        let peer = members
            .find(|m| Some(*m) != me)
            .or(chat.member_ids.first())?;
        self.contacts.get(peer).map(AsRef::as_ref)
    }
}
