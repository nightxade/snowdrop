//! What stands for a person or a group: a picture, or initials on a colour.

use snowdrop_domain::color::{color_for_id, initials_for};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::ConversationKind;

use crate::look::Look;

/// A group's differs from a person's, so that the two never read alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Circle,
    Rounded,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Face {
    pub initials: String,
    /// A CSS colour, as in [`snowdrop_domain::contact::Contact::color`].
    pub color: String,
    pub shape: Shape,
}

impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Face").finish_non_exhaustive()
    }
}

impl Face {
    pub(crate) fn of_person(contact: &Contact) -> Self {
        Self {
            initials: initials_for(&contact.name),
            color: contact.color.clone(),
            shape: Shape::Circle,
        }
    }

    /// A direct chat looks like the person.
    pub(crate) fn of_chat(look: &Look<'_>, chat: &Conversation) -> Self {
        if let Some(peer) = look.peer(chat) {
            return Self::of_person(peer);
        }
        Self {
            initials: initials_for(&chat.title),
            color: color_for_id(chat.id.as_ref()),
            shape: match chat.kind {
                ConversationKind::Group => Shape::Rounded,
                ConversationKind::Direct => Shape::Circle,
            },
        }
    }
}
