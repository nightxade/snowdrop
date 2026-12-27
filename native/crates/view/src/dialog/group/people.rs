//! The people to pick from, for a group.

use std::fmt;
use std::rc::Rc;

use indexmap::IndexSet;
use snowdrop_app::Snowdrop;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_domain::contact::{Contact, format_phone};
use snowdrop_domain::contacts::composable_contacts;
use snowdrop_domain::text::trim;
use snowdrop_domain::{ContactId, ConversationId};

use super::Access;
use crate::face::Face;
use crate::look::Look;
use crate::members::known;
use crate::new_message::found_by;

/// Someone to pick.
#[derive(Clone, PartialEq, Eq)]
pub struct Pick {
    pub who: ContactId,
    pub name: String,
    /// Their number, or why they cannot be picked.
    pub about: Option<String>,
    pub face: Face,
    pub picked: bool,
    /// They cannot be picked, and look as if they were.
    pub is_fixed: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct PeopleList {
    pub count: usize,
    pub picked: Vec<(ContactId, String)>,
    pub all: Vec<Pick>,
    /// Said when there is nobody.
    pub nothing: String,
}

#[derive(Clone)]
enum Of {
    /// Everyone the user can write to.
    Contacts,
    /// Those of them who can join this group.
    Joining(ConversationId),
    /// Who can be an admin of this group in the user's place.
    Successors(ConversationId),
}

/// Whom the user picks, and from whom.
#[derive(Clone)]
pub struct People {
    of: Of,
    picked: IndexSet<ContactId>,
}

macro_rules! quiet {
    ($($of:ident),*) => {$(
        impl fmt::Debug for $of {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($of)).finish_non_exhaustive()
            }
        }
    )*};
}
quiet!(Pick, PeopleList, People);

impl People {
    fn new(of: Of) -> Self {
        Self {
            of,
            picked: IndexSet::new(),
        }
    }

    pub fn contacts() -> Self {
        Self::new(Of::Contacts)
    }

    pub fn joining(group: &ConversationId) -> Self {
        Self::new(Of::Joining(group.clone()))
    }

    pub fn successors(group: &ConversationId) -> Self {
        Self::new(Of::Successors(group.clone()))
    }

    /// What the list is called.
    pub fn title(&self) -> &'static str {
        match self.of {
            Of::Contacts | Of::Joining(_) => "Contacts",
            Of::Successors(_) => "New admins",
        }
    }

    /// What the field to search in is called.
    pub fn search_label(&self) -> &'static str {
        match self.of {
            Of::Contacts => "Search contacts for the new group",
            Of::Joining(_) => "Search contacts to add",
            Of::Successors(_) => "Search members",
        }
    }

    pub fn pick(&mut self, who: &ContactId, on: bool) {
        if on {
            self.picked.insert(who.clone());
        } else {
            self.picked.shift_remove(who);
        }
    }

    pub fn count(&self) -> usize {
        self.picked.len()
    }

    pub fn picked(&self) -> Vec<ContactId> {
        self.picked.iter().cloned().collect()
    }

    /// Lets go of who can no longer be picked: they joined meanwhile, or left.
    pub fn catch_up(&mut self, app: &Snowdrop) {
        match &self.of {
            Of::Contacts => {}
            Of::Joining(group) => {
                let access = Access::of(app, group);
                self.picked
                    .retain(|who| access.as_ref().is_none_or(|a| refusal(a, who).is_none()));
            }
            Of::Successors(group) => {
                let access = Access::of(app, group);
                self.picked.retain(|who| {
                    let members = access.as_ref().map(|a| &a.group.member_ids);
                    members.is_none_or(|members| members.contains(who))
                });
            }
        }
    }

    pub fn list(&self, app: &Snowdrop, order: &TitleOrder, query: &str) -> PeopleList {
        let text = trim(query);
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let contacts = app.stores.contacts.get();
        let session = app.stores.session.get();
        let me = session.self_id();
        let access = match &self.of {
            Of::Contacts => None,
            Of::Joining(group) | Of::Successors(group) => Access::of(app, group),
        };
        let everyone: Vec<Rc<Contact>> =
            if let (Of::Successors(_), Some(access)) = (&self.of, &access) {
                let others = access
                    .group
                    .member_ids
                    .iter()
                    .filter(|who| Some(*who) != me);
                let mut others: Vec<_> = others.map(|who| known(&look, who)).collect();
                others.sort_by(|a, b| order.compare(&a.name, &b.name));
                others
            } else {
                let all = contacts.all().map(AsRef::as_ref);
                let listed = composable_contacts(all, me, order);
                let shared = listed.into_iter().filter_map(|c| contacts.get(&c.id));
                shared.cloned().collect()
            };
        let picks = everyone.iter().filter(|c| self.picked.contains(&c.id));
        let picked = picks.map(|c| (c.id.clone(), c.name.clone())).collect();
        let pick = |contact: &Rc<Contact>| {
            let joining = matches!(self.of, Of::Joining(_)).then_some(access.as_ref());
            let why = joining.flatten().and_then(|a| refusal(a, &contact.id));
            Pick {
                who: contact.id.clone(),
                name: contact.name.clone(),
                about: why
                    .map(str::to_owned)
                    .or_else(|| contact.number.as_deref().map(format_phone)),
                face: Face::of_person(&look, contact, None),
                picked: self.picked.contains(&contact.id) || why.is_some(),
                is_fixed: why.is_some(),
            }
        };
        PeopleList {
            count: self.picked.len(),
            picked,
            all: matching(&everyone, text).into_iter().map(pick).collect(),
            nothing: match (&self.of, text) {
                (Of::Successors(_), "") => "No other members.".to_owned(),
                (_, "") => "No contacts yet.".to_owned(),
                _ => format!("Nothing matches “{text}”."),
            },
        }
    }
}

/// Why someone cannot be added to a group.
fn refusal(access: &Access, who: &ContactId) -> Option<&'static str> {
    let group = &access.group;
    let is_in = |ids: &Option<Vec<ContactId>>| ids.as_ref().is_some_and(|ids| ids.contains(who));
    if group.member_ids.contains(who) {
        Some("In this group")
    } else if is_in(&group.pending_member_ids) {
        Some("Invited")
    } else if is_in(&group.requesting_member_ids) {
        Some("Asking to join")
    } else if is_in(&group.banned_ids) {
        Some("Banned from this group")
    } else {
        None
    }
}

/// Whose name or number has `text`, the best first. All of them if it is empty.
fn matching<'a>(contacts: &'a [Rc<Contact>], text: &str) -> Vec<&'a Rc<Contact>> {
    if text.is_empty() {
        return contacts.iter().collect();
    }
    let score = |contact: &'a Rc<Contact>| Some((found_by(text, contact)?.score, contact));
    let mut found: Vec<(f64, &Rc<Contact>)> = contacts.iter().filter_map(score).collect();
    found.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    found.into_iter().map(|(_, contact)| contact).collect()
}
