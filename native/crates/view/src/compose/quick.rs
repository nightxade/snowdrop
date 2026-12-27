//! Stepping an answer or an edit from message to message, without leaving the composer.

use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_app::messages::OnMessage;
use snowdrop_core::stores::ui::Ui;
use snowdrop_domain::message_actions::MessagePermissions;
use snowdrop_domain::{ConversationId, Message, MessageId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toward {
    Older,
    Newer,
}

/// What a step came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stepped {
    Nowhere,
    /// This is now the one that is answered or edited.
    To(MessageId),
    /// It is at the oldest that is loaded: older ones are wanted.
    AtOldest,
    /// It went past the newest, and nothing is answered or edited any more.
    Past,
}

/// Answers the message beside the one that is answered now, or the newest. Past the newest the
/// answer is taken back. What is being written stays.
pub fn step_reply(app: &Snowdrop, chat: &ConversationId, toward: Toward) -> Stepped {
    let now = app
        .stores
        .ui
        .get()
        .reply(chat)
        .map(|reply| reply.to.clone());
    let beside = Beside::of(app, chat, now.as_ref(), toward, |may| may.can_reply);
    match (beside.next, toward) {
        (Some(next), _) => {
            app.act(Action::Message(
                chat.clone(),
                next.clone(),
                OnMessage::Reply,
            ));
            Stepped::To(next)
        }
        (None, Toward::Older) if beside.from_one => Stepped::AtOldest,
        (None, Toward::Newer) if beside.from_one => {
            app.stores.ui.update(|ui| ui.set_reply(chat, None, None));
            Stepped::Past
        }
        (None, _) => Stepped::Nowhere,
    }
}

/// Edits the message beside the one that is edited now, or the newest that can be. What was typed
/// into the one it leaves is there again when that one is edited again.
pub fn step_edit(app: &Snowdrop, chat: &ConversationId, toward: Toward) -> Stepped {
    let now = {
        let ui = app.stores.ui.get();
        let here = ui.editing().filter(|editing| editing.chat == *chat);
        here.map(|editing| editing.message.clone())
    };
    let beside = Beside::of(app, chat, now.as_ref(), toward, |may| may.can_edit);
    match (beside.next, toward) {
        (Some(next), _) => {
            app.act(Action::Message(chat.clone(), next.clone(), OnMessage::Edit));
            Stepped::To(next)
        }
        // Also when the one that is edited is no longer loaded.
        (None, Toward::Newer) if now.is_some() => {
            app.stores.ui.update(Ui::close_edit_keeping_draft);
            Stepped::Past
        }
        (None, _) => Stepped::Nowhere,
    }
}

struct Beside {
    next: Option<MessageId>,
    /// The one to go on from is loaded.
    from_one: bool,
}

impl Beside {
    /// The next one from `now` that `accept` takes. From nowhere it is the newest.
    fn of(
        app: &Snowdrop,
        chat: &ConversationId,
        now: Option<&MessageId>,
        toward: Toward,
        accept: impl Fn(&MessagePermissions) -> bool,
    ) -> Self {
        let messages = app.stores.messages.get();
        let loaded = messages.window(chat).map_or(&[][..], |w| w.messages());
        let at = now.and_then(|now| loaded.iter().position(|m| m.id == *now));
        let takes = |message: &&Rc<Message>| accept(&app.permissions(message));
        let next = match (toward, at) {
            (Toward::Older, at) => loaded[..at.unwrap_or(loaded.len())].iter().rfind(takes),
            (Toward::Newer, Some(at)) => loaded[at + 1..].iter().find(takes),
            (Toward::Newer, None) => None,
        };
        Self {
            next: next.map(|message| message.id.clone()),
            from_one: at.is_some(),
        }
    }
}
