//! What the user does with one message.

use std::future::Future;
use std::rc::Rc;

use snowdrop_core::backend::Feature;
use snowdrop_core::error::Result;
use snowdrop_core::services::send::PollOutcome;
use snowdrop_core::stores::message_requests::request_state;
use snowdrop_core::stores::ui::{DeleteFor, NewToast, ToastKind};
use snowdrop_domain::editing::edit_refusal;
use snowdrop_domain::message_actions::{
    ActionFacts, Capabilities, MessagePermissions, message_permissions,
};
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_domain::{ConversationId, Message, MessageId};

use crate::Snowdrop;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnMessage {
    /// Reacts with this emoji, or takes that reaction back.
    React(String),
    /// What is written next answers it.
    Reply,
    /// Opens its editor.
    Edit,
    Pin(bool),
    Delete(DeleteFor),
    /// The whole answer of the user, as the numbers of the options. None takes it back.
    Vote(Vec<usize>),
    EndPoll,
}

impl Snowdrop {
    /// A loaded message. One that was still being sent is found by its old id too.
    pub fn message(&self, chat: &ConversationId, id: &MessageId) -> Option<Rc<Message>> {
        let messages = self.stores.messages.get();
        let sent = || messages.find_by_nonce(chat, id.nonce()?);
        messages.message(chat, id).or_else(sent).cloned()
    }

    /// What the user may do with a message now.
    pub fn permissions(&self, message: &Message) -> MessagePermissions {
        let stores = &self.stores;
        let conversations = stores.conversations.get();
        let session = stores.session.get();
        let chat = &message.conversation_id;
        let request = request_state(
            &conversations,
            &stores.contacts.get(),
            &stores.local.get(),
            session.self_id(),
            chat,
        );
        let facts = ActionFacts {
            self_id: session.self_id(),
            conversation: conversations.get(chat).map(AsRef::as_ref),
            accepted: request == MessageRequestState::Accepted,
            blocked: request == MessageRequestState::Blocked,
            capabilities: Capabilities {
                pin: self.app.can(Feature::Pins),
                admin_delete: self.app.can(Feature::AdminDelete),
                polls: self.app.can(Feature::Polls),
            },
            now: self.app.runtime.now(),
        };
        message_permissions(message, &facts)
    }

    pub(crate) fn on_message(&self, chat: &ConversationId, id: &MessageId, what: OnMessage) {
        let Some(message) = self.message(chat, id) else {
            return;
        };
        match what {
            OnMessage::React(emoji) => self.react(&message, &emoji),
            OnMessage::Reply => {
                let to = Some(message.id.clone());
                let ui = &self.stores.ui;
                ui.update(|ui| ui.set_reply(chat, to, Some(message)));
            }
            OnMessage::Edit => self.start_edit(&message),
            OnMessage::Pin(pin) => {
                let (done, failed) = if pin {
                    ("Message pinned", "Couldn't pin that message")
                } else {
                    ("Message unpinned", "Couldn't unpin that message")
                };
                self.told(self.send.pin(&message, pin), Some(done), failed);
            }
            OnMessage::Delete(DeleteFor::Everyone) => {
                let gone = self.send.delete_for_everyone(&message);
                self.told(gone, None, "Couldn't delete that message");
            }
            OnMessage::Delete(DeleteFor::EveryoneAsAdmin) => {
                let gone = self.send.admin_delete(&message);
                self.told(gone, None, "Couldn't delete that message");
            }
            OnMessage::Delete(DeleteFor::Me) => {
                let gone = self.send.delete_for_me(&message);
                let gone = async move { gone.await.map(|()| true) };
                self.told(gone, None, "Couldn't delete that message");
            }
            OnMessage::Vote(options) => {
                let voted = self.send.vote_poll(&message, &options);
                let voted = async move { Ok(voted.await? != PollOutcome::Failed) };
                self.told(voted, None, "Couldn't send your vote");
            }
            OnMessage::EndPoll => {
                let ended = self.send.end_poll(&message);
                let ended = async move { Ok(ended.await? != PollOutcome::Failed) };
                self.told(ended, None, "Couldn't end the poll");
            }
        }
    }

    fn react(&self, message: &Message, emoji: &str) {
        let same = || message.reactions.iter().filter(|r| r.emoji == emoji);
        if same().next().is_none() {
            self.stores.local.update(|l| l.note_reaction_used(emoji));
        }
        let is_own = {
            let session = self.stores.session.get();
            same().any(|r| Some(&r.author_id) == session.self_id())
        };
        let failed = if is_own {
            "Couldn't remove your reaction"
        } else {
            "Couldn't send your reaction"
        };
        self.told(self.send.toggle_reaction(message, emoji), None, failed);
    }

    /// A row on screen can outlive the time in which its message may be edited. It is said now,
    /// not once something was typed.
    fn start_edit(&self, message: &Message) {
        let now = self.app.runtime.now();
        let refusal = edit_refusal(message, self.stores.session.get().self_id(), now);
        let why = match refusal {
            Some(refusal) => refusal.message(),
            None if self.permissions(message).can_edit => {
                let ui = &self.stores.ui;
                ui.update(|ui| ui.start_edit(&message.conversation_id, &message.id));
                return;
            }
            None => "You can't edit messages in this chat.".to_owned(),
        };
        self.tell(ToastKind::Error, why);
    }

    /// Sees something through, and says how it went. What could not be done is taken back.
    fn told(
        &self,
        work: impl Future<Output = Result<bool>> + 'static,
        done: Option<&'static str>,
        failed: &'static str,
    ) {
        let ui = self.stores.ui.clone();
        let see = async move {
            let went_well = work.await.unwrap_or_else(|error| {
                log::error!("acting on a message failed: {:?}", error.kind);
                false
            });
            let toast = if went_well {
                done.map(|done| NewToast::new(ToastKind::Success, done))
            } else {
                Some(NewToast::new(ToastKind::Error, failed))
            };
            if let Some(toast) = toast {
                ui.update(|ui| ui.push_toast(toast));
            }
        };
        self.app.runtime.spawn(see).detach();
    }
}
