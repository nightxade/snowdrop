//! What can be done with a message without its menu: from the bar over it, and by one key.

use std::time::Duration;

use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_app::messages::OnMessage;
use snowdrop_core::stores::ui::{DeleteFor, MessageDialog, Modal};
use snowdrop_domain::editing::windows_close_at;
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::message_actions::{MessagePermissions, retry_copy};
use snowdrop_domain::{ConversationId, MessageId};
use snowdrop_plugins::ToolKind;

use crate::menu::{Choice, copy_markdown, copy_text};

/// What the bar over a message has, from the left. Its last button is the menu, or while Ctrl and
/// Shift are held the one that deletes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HoverBar {
    /// Instead of reactions, for a message that did not go out: what sending it again is called.
    pub retry: Option<&'static str>,
    /// The emoji that are a click away. None where there are no reactions.
    pub reactions: Option<Vec<String>>,
    pub reply: bool,
    pub edit: bool,
    /// Of plugins.
    pub tools: Vec<ToolKind>,
    pub delete: Option<DeleteFor>,
}

impl HoverBar {
    /// `None` where there is no bar: for what is no message of anyone, and while it is edited.
    pub fn of(app: &Snowdrop, chat: &ConversationId, id: &MessageId) -> Option<Self> {
        let message = app.message(chat, id)?;
        let is_edited = {
            let ui = app.stores.ui.get();
            ui.editing().is_some_and(|e| e.message == message.id)
        };
        if message.kind != MessageKind::Normal || is_edited {
            return None;
        }
        let may = app.permissions(&message);
        let retry = may.can_retry.then(|| retry_copy(&message).menu_label);
        let reactions = (retry.is_none() && may.can_react).then(|| {
            let local = app.stores.local.get();
            local
                .quick_reactions()
                .into_iter()
                .map(Into::into)
                .collect()
        });
        Some(Self {
            retry,
            reactions,
            reply: may.can_reply,
            edit: may.can_edit,
            tools: app
                .plugins
                .slots
                .tools_for(&message)
                .iter()
                .filter(|tool| (tool.in_bar)())
                .map(|tool| tool.kind)
                .collect(),
            delete: delete_for(&may),
        })
    }
}

/// For everyone where that is possible, as one does with one's own.
fn delete_for(may: &MessagePermissions) -> Option<DeleteFor> {
    may.can_delete.then_some(if may.can_delete_for_everyone {
        DeleteFor::Everyone
    } else {
        DeleteFor::Me
    })
}

/// What a key or a command means to the message that has the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
    React,
    Reply,
    Edit,
    Forward,
    CopyText,
    CopyMarkdown,
    Pin,
    Delete,
}

impl Stroke {
    /// What it comes to now, if the message lets that be done.
    pub fn choice(self, app: &Snowdrop, chat: &ConversationId, id: &MessageId) -> Option<Choice> {
        let message = app.message(chat, id)?;
        let may = app.permissions(&message);
        let act = |what| Action::Message(chat.clone(), message.id.clone(), what);
        let open = |modal| Choice::Act(Action::Open(modal));
        match self {
            Self::React => may
                .can_react
                .then(|| Choice::PickReaction(message.id.clone())),
            Self::Reply => may.can_reply.then(|| Choice::Act(act(OnMessage::Reply))),
            // Where it cannot be edited any more, it says why.
            Self::Edit => may.own.then(|| Choice::Act(act(OnMessage::Edit))),
            Self::Forward => may.can_forward.then(|| {
                open(Modal::Forward {
                    chat: chat.clone(),
                    messages: vec![message.id.clone()],
                })
            }),
            Self::CopyText => may.can_copy.then(|| copy_text(app, &message)),
            Self::CopyMarkdown => may.can_copy.then(|| copy_markdown(app, &message)),
            Self::Pin => may.can_pin.then(|| {
                open(Modal::Message {
                    chat: chat.clone(),
                    message: message.id.clone(),
                    dialog: MessageDialog::Pin(message.pinned != Some(true)),
                })
            }),
            Self::Delete => delete_for(&may).map(|whom| {
                open(Modal::Message {
                    chat: chat.clone(),
                    message: message.id.clone(),
                    dialog: MessageDialog::Delete(whom),
                })
            }),
        }
    }
}

/// Whom deleting the message right away is for.
pub fn quick_delete(app: &Snowdrop, chat: &ConversationId, id: &MessageId) -> Option<DeleteFor> {
    let message = app.message(chat, id)?;
    delete_for(&app.permissions(&message))
}

/// How long until less can be done with the message, only because it is a day old then.
pub fn ages_in(app: &Snowdrop, chat: &ConversationId, id: &MessageId) -> Option<Duration> {
    let message = app.message(chat, id)?;
    let at = windows_close_at(&message, app.stores.session.get().self_id())?;
    let left = u64::try_from(at - app.app().runtime.now()).ok()?;
    (left > 0).then(|| Duration::from_millis(left))
}
