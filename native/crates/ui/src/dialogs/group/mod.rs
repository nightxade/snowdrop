//! The dialogs about a group.

mod add;
mod edit;
mod form;
mod link;
mod new;
mod rules;

pub use add::AddMembers;
pub use edit::EditGroup;
pub use link::GroupLinkDialog;
pub use new::NewGroup;
pub use rules::Permissions;
