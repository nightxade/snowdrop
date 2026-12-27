//! The dialogs.

mod checklist;
mod details;
mod emoji;
mod forward;
mod forwarded;
mod naming;
mod new_message;
mod new_poll;
mod poll;
mod question;
mod search_all;
mod shortcuts;
mod space;
mod sticker;
mod switcher;

use std::rc::Rc;

use snowdrop_core::stores::ui::{MessageDialog, Modal};
use snowdrop_view::dialog::{CategoryDialog, FolderDialog, SpaceDialog};

use crate::context::Context;
use crate::modal::Dialog;

/// The dialog for `modal`, unless what it is about is gone.
pub fn open(context: &Context, modal: &Modal) -> Option<Rc<dyn Dialog>> {
    let app = &context.app;
    match modal {
        Modal::CreateSpace { chats } => {
            Some(space::Space::new(context, SpaceDialog::create(app, chats)))
        }
        Modal::EditSpace(id) => Some(space::Space::new(context, SpaceDialog::edit(app, id)?)),
        Modal::EditFolder(id) => {
            let folder = FolderDialog::new(app, id)?;
            Some(naming::Naming::folder(context, folder))
        }
        Modal::Category { space, category } => {
            let category = CategoryDialog::new(app, space, category.as_ref());
            Some(naming::Naming::category(context, category))
        }
        Modal::Forward { chat, messages } => Some(forward::Forward::new(context, chat, messages)?),
        Modal::NewPoll(chat) => Some(new_poll::NewPoll::new(context, chat)),
        Modal::Message {
            chat,
            message,
            dialog: MessageDialog::Details,
        } => Some(details::MessageDetails::new(context, chat, message)?),
        Modal::Message {
            chat,
            message,
            dialog: MessageDialog::PollVotes,
        } => Some(poll::PollDetails::new(context, chat, message)?),
        Modal::Message {
            chat,
            message,
            dialog: MessageDialog::StickerPack,
        } => Some(sticker::PackDetails::new(context, chat, message)?),
        Modal::Message {
            chat,
            message,
            dialog: MessageDialog::Emoji(name),
        } => Some(emoji::TakeEmoji::new(context, chat, message, name)?),
        Modal::DeleteSpace(_)
        | Modal::Block { .. }
        | Modal::DeleteRequest { .. }
        | Modal::Message { .. } => Some(question::Asking::new(context, modal.clone())?),
        Modal::Switcher { query } => {
            let query = query.as_deref().unwrap_or_default();
            Some(switcher::Switcher::new(context, query))
        }
        Modal::NewMessage => Some(new_message::NewMessage::new(context)),
        Modal::Shortcuts => Some(shortcuts::Shortcuts::new(context)),
        Modal::SearchAll => Some(search_all::SearchAll::new(context)),
        // Not built yet.
        _ => None,
    }
}
