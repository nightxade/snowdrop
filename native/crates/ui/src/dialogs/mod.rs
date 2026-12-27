//! The dialogs.

mod checklist;
mod details;
mod naming;
mod question;
mod space;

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
        Modal::Message {
            chat,
            message,
            dialog: MessageDialog::Details,
        } => Some(details::MessageDetails::new(context, chat, message)?),
        // Not built yet.
        Modal::Message {
            dialog: MessageDialog::StickerPack | MessageDialog::Emoji(_),
            ..
        } => None,
        Modal::DeleteSpace(_) | Modal::Block { .. } | Modal::Message { .. } => {
            Some(question::Asking::new(context, modal.clone())?)
        }
        // Not built yet.
        _ => None,
    }
}
