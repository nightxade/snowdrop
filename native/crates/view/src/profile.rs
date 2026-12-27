//! The card of a person.

use snowdrop_app::Snowdrop;
use snowdrop_domain::contact::format_phone;
use snowdrop_domain::{ContactId, ConversationId};

use crate::face::Face;
use crate::look::Look;
use crate::members::{known, message, safety_number};
use crate::menu::{Item, block};

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub face: Face,
    pub name: String,
    pub is_self: bool,
    pub verified: bool,
    /// The name they gave themselves, where the user calls them something else.
    pub profile_name: Option<String>,
    /// What they are, in the group it was opened from and to the user.
    pub roles: Vec<&'static str>,
    pub about: Option<String>,
    pub phone: Option<String>,
    pub message: Option<Item>,
    pub safety: Option<Item>,
    pub block: Option<Item>,
}

impl Profile {
    /// Of someone, in the chat it was opened from.
    pub fn of(app: &Snowdrop, who: &ContactId, chat: Option<&ConversationId>) -> Self {
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let contact = known(&look, who);
        let group = chat.and_then(|chat| look.conversations.get(chat));
        let is_admin = group.is_some_and(|group| group.admin_ids.contains(who));
        let verified = app.stores.identities.get().is_verified(who);
        let about = [&contact.about_emoji, &contact.about];
        let about = about.into_iter().flatten().filter(|part| !part.is_empty());
        let about: Vec<&str> = about.map(String::as_str).collect();
        let block = block(app, &ConversationId::direct(who));
        let profile_name = contact.profile_name.clone();
        Self {
            face: Face::of_person(&look, &contact, chat),
            name: contact.name.clone(),
            is_self: contact.is_self,
            verified: verified && !contact.is_self,
            profile_name: profile_name.filter(|name| !name.is_empty() && *name != contact.name),
            roles: [
                is_admin.then_some("Group admin"),
                // Not of the user themselves, whom nobody can block.
                (contact.blocked && !contact.is_self).then_some("Blocked"),
            ]
            .into_iter()
            .flatten()
            .collect(),
            about: (!about.is_empty()).then(|| about.join(" ")),
            phone: contact.number.as_deref().map(format_phone),
            message: message(&contact),
            safety: safety_number(app, &contact),
            block,
        }
    }
}

/// Finds out whether the user verified someone, if that is not known yet.
pub fn ask_for_trust_in(app: &Snowdrop, who: &ContactId) {
    let is_me = app.stores.session.get().self_id() == Some(who);
    let is_known = app.stores.identities.get().trust(who).is_some();
    if !is_me && !is_known && app.identities.available() {
        let ask = app.identities.refresh_trust(who.clone());
        app.app().runtime.spawn(ask).detach();
    }
}
