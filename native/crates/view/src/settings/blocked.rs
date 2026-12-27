//! Who the user blocked.

use std::fmt;

use snowdrop_app::Snowdrop;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_domain::ConversationId;
use snowdrop_domain::contact::format_phone;
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::text::strip_bidi_controls;

use crate::face::Face;
use crate::look::Look;

#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    pub chat: ConversationId,
    pub name: String,
    /// Their number, or how many are in the group.
    pub detail: String,
    pub face: Face,
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry").finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blocked {
    /// Also those who were never written to.
    pub people: Vec<Entry>,
    /// The user left them; what was written is still here.
    pub groups: Vec<Entry>,
}

impl Blocked {
    pub fn of(app: &Snowdrop, order: &TitleOrder) -> Self {
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let blocked = look.contacts.all().filter(|c| c.blocked && !c.is_self);
        let people = blocked.map(|contact| Entry {
            chat: ConversationId::direct(&contact.id),
            name: strip_bidi_controls(&contact.name).into_owned(),
            detail: contact
                .number
                .as_deref()
                .map(format_phone)
                .unwrap_or_default(),
            face: Face::of_person(&look, contact, None),
        });
        let is_group = |kind| kind == ConversationKind::Group;
        let blocked = look
            .conversations
            .all()
            .filter(|c| c.blocked && is_group(c.kind));
        let groups = blocked.map(|group| {
            let count = group.member_ids.len();
            let s = if count == 1 { "" } else { "s" };
            Entry {
                chat: group.id.clone(),
                name: strip_bidi_controls(&group.title).into_owned(),
                detail: format!("Group, {count} member{s}"),
                face: Face::of_chat(&look, group),
            }
        });
        let sorted = |mut all: Vec<Entry>| {
            all.sort_by(|a, b| order.compare(&a.name, &b.name));
            all
        };
        Self {
            people: sorted(people.collect()),
            groups: sorted(groups.collect()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.people.is_empty() && self.groups.is_empty()
    }

    fn chats(&self) -> impl DoubleEndedIterator<Item = &ConversationId> + Clone {
        self.people
            .iter()
            .chain(&self.groups)
            .map(|entry| &entry.chat)
    }

    pub fn has(&self, chat: &ConversationId) -> bool {
        self.chats().any(|one| one == chat)
    }

    /// Where the focus goes when `gone` left `before`: to the next, else to the one before it.
    pub fn beside(&self, before: &Self, gone: &ConversationId) -> Option<ConversationId> {
        let is_here = |chat: &&ConversationId| self.has(chat);
        let mut after = before.chats().skip_while(|chat| *chat != gone).skip(1);
        let mut earlier = before
            .chats()
            .rev()
            .skip_while(|chat| *chat != gone)
            .skip(1);
        after
            .find(is_here)
            .or_else(|| earlier.find(is_here))
            .cloned()
    }
}
