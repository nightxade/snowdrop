//! The dialogs.

mod checklist;
pub mod confirm;
mod details;
mod emoji;
pub mod erase;
pub mod export;
mod forward;
mod forwarded;
mod group;
mod naming;
mod new_message;
mod new_poll;
pub mod passphrase;
mod people;
mod poll;
mod question;
pub mod recovery;
pub mod reload;
mod safety;
mod search_all;
pub mod shortcuts;
pub mod sign_out;
mod space;
mod sticker;
mod switcher;

use std::rc::Rc;

use snowdrop_core::stores::ui::{GroupDialog, MessageDialog, Modal};
use snowdrop_view::dialog::{CategoryDialog, FolderDialog, SpaceDialog};

use crate::context::Context;
use crate::modal::{Dialog, dismiss};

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
        | Modal::Message { .. }
        | Modal::Group {
            dialog: GroupDialog::Leave | GroupDialog::Member { .. },
            ..
        } => Some(question::Asking::new(context, modal.clone())?),
        Modal::Switcher { query } => {
            let query = query.as_deref().unwrap_or_default();
            Some(switcher::Switcher::new(context, query))
        }
        Modal::NewMessage => Some(new_message::NewMessage::new(context)),
        Modal::Shortcuts => Some(shortcuts::Shortcuts::new(context)),
        Modal::SearchAll => Some(search_all::SearchAll::new(context)),
        Modal::NewGroup => Some(group::NewGroup::new(context)),
        Modal::Group { chat, dialog } => match dialog {
            GroupDialog::Edit => Some(group::EditGroup::new(context, chat)?),
            GroupDialog::AddMembers => Some(group::AddMembers::new(context, chat)?),
            GroupDialog::Link => Some(group::GroupLinkDialog::new(context, chat)?),
            GroupDialog::Permissions => Some(group::Permissions::new(context, chat)?),
            GroupDialog::Leave | GroupDialog::Member { .. } => None,
        },
        Modal::SafetyNumber(who) => Some(safety::Verify::new(context, who)),
        Modal::SafetyNumberChange {
            chat,
            nonce,
            contacts,
        } => {
            let review = safety::Review::new(context, chat, nonce, contacts)?;
            Some(Rc::new(safety::Reviewing(review)))
        }
        Modal::SignOut => Some(sign_out::SignOut::new(context, dismiss)),
        // The settings are a layer of their own.
        Modal::Settings { .. } => None,
    }
}
