//! What stands for a person or a group: a picture, or initials on a colour.

use std::sync::Arc;

use snowdrop_domain::avatar::AvatarRef;
use snowdrop_domain::color::{color_for_id, initials_for};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::message_requests::{MessageRequestState, is_trusted_contact};
use snowdrop_domain::{ContactId, ConversationId};

use crate::look::Look;

/// The colour of someone who is not known.
const NOBODY: &str = "var(--snowdrop-avatar-1)";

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
    /// Where a picture may come from: see [`crate::Portraits`].
    pub portrait: Option<Box<Portrait>>,
}

/// Whose picture it is, and whether it may be shown.
#[derive(Clone, PartialEq, Eq)]
pub struct Portrait {
    pub(crate) who: AvatarRef,
    /// Another one when the picture may have changed.
    version: Option<i64>,
    /// They are among the user's contacts, whose pictures the phone may have.
    is_contact: bool,
    /// As a `data:` URL: one that was just set, say.
    pub(crate) known: Option<Arc<str>>,
    /// It is a stranger's. It is neither fetched nor shown before the user accepts the chat or
    /// asks for it.
    pub(crate) held: bool,
    /// There is one, as far as is known without asking.
    pub(crate) exists: bool,
}

impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Face").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Portrait {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Portrait").finish_non_exhaustive()
    }
}

impl Face {
    /// Of a person, in the chat it is seen in: in one the user accepted even a stranger is shown.
    pub(crate) fn of_person(
        look: &Look<'_>,
        contact: &Contact,
        chat: Option<&ConversationId>,
    ) -> Self {
        Self {
            initials: initials_for(&contact.name),
            color: contact.color.clone(),
            shape: Shape::Circle,
            portrait: Some(Portrait::of_person(look, &contact.id, chat).into()),
        }
    }

    /// Of someone who may not be known.
    pub(crate) fn of_anyone(
        look: &Look<'_>,
        who: &ContactId,
        chat: Option<&ConversationId>,
    ) -> Self {
        let contact = look.contacts.get(who);
        Self {
            initials: initials_for(look.contacts.display_name(who)),
            color: contact.map_or(NOBODY, |contact| &contact.color).to_owned(),
            shape: Shape::Circle,
            portrait: Some(Portrait::of_person(look, who, chat).into()),
        }
    }

    /// Of the user, who may not be known yet.
    pub(crate) fn of_user(me: Option<&Contact>) -> Self {
        Self {
            initials: initials_for(me.map_or("You", |me| &me.name)),
            color: me.map_or(NOBODY, |me| &me.color).to_owned(),
            shape: Shape::Circle,
            portrait: me.map(|me| Portrait::of_contact(&me.id, Some(me), false).into()),
        }
    }

    /// Whether there are faces among the messages. Everywhere else there always are.
    pub(crate) fn among_messages(look: &Look<'_>) -> bool {
        look.settings.appearance.has_pictures_in_chats()
    }

    /// Of someone in the messages of a chat, unless the user wants none there.
    pub(crate) fn in_chat(look: &Look<'_>, who: &ContactId, chat: &ConversationId) -> Option<Self> {
        Self::among_messages(look).then(|| Self::of_anyone(look, who, Some(chat)))
    }

    /// Of someone who is quoted. It is too small for initials.
    pub(crate) fn quoted(look: &Look<'_>, who: &ContactId, chat: &ConversationId) -> Option<Self> {
        let face = Self::in_chat(look, who, chat)?;
        Some(Self {
            initials: String::new(),
            ..face
        })
    }

    /// A direct chat looks like the person.
    pub(crate) fn of_chat(look: &Look<'_>, chat: &Conversation) -> Self {
        if let Some(peer) = look.peer(chat) {
            return Self::of_person(look, peer, Some(&chat.id));
        }
        let is_group = chat.kind == ConversationKind::Group;
        Self {
            initials: initials_for(&chat.title),
            color: color_for_id(chat.id.as_ref()),
            shape: if is_group {
                Shape::Rounded
            } else {
                Shape::Circle
            },
            portrait: is_group.then(|| {
                Box::new(Portrait {
                    who: AvatarRef::Group(chat.id.clone()),
                    version: chat.avatar_version,
                    is_contact: false,
                    known: chat.avatar_url.clone(),
                    held: look.request_state(&chat.id) != MessageRequestState::Accepted,
                    exists: false,
                })
            }),
        }
    }
}

impl Portrait {
    /// Whether both are of the same person or group, whatever has changed about them.
    pub fn is_of_same(&self, other: &Self) -> bool {
        self.who == other.who
    }

    fn of_person(look: &Look<'_>, who: &ContactId, chat: Option<&ConversationId>) -> Self {
        let contact = look.contacts.get(who).map(AsRef::as_ref);
        let is_trusted = look.session.self_id() == Some(who) || is_trusted_contact(contact);
        let is_accepted =
            || chat.is_some_and(|c| look.request_state(c) == MessageRequestState::Accepted);
        Self::of_contact(who, contact, !is_trusted && !is_accepted())
    }

    fn of_contact(who: &ContactId, contact: Option<&Contact>, held: bool) -> Self {
        Self {
            who: AvatarRef::Contact(who.clone()),
            version: contact.and_then(|contact| contact.avatar_version),
            is_contact: contact.is_some_and(|contact| contact.in_contacts),
            known: contact.and_then(|contact| contact.avatar_url.clone()),
            held,
            exists: contact.is_some_and(|contact| contact.has_avatar),
        }
    }
}
