//! Who is in a group, who asked to join it, and who was invited.

use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_core::stores::ui::{GroupDialog, MemberAction, Modal};
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_domain::color::color_for_id;
use snowdrop_domain::contact::{Contact, format_phone};
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::groups::{can_add_members, can_manage_group};
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::text::strip_bidi_controls;
use snowdrop_domain::{ContactId, ConversationId};

use crate::face::Face;
use crate::look::Look;
use crate::menu::{Choice, Entry, Glyph, Item, block};

#[derive(Clone, Debug, PartialEq)]
pub struct Members {
    /// For whoever may.
    pub add: Option<Item>,
    /// Admins, then everyone else.
    pub people: Vec<Line<Member>>,
    /// Those who asked, then those who were invited.
    pub pending: Vec<Line<Pending>>,
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq)]
pub enum Line<T> {
    /// Over the lines of a kind, with how many there are.
    Heading(&'static str, usize),
    Row(T),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Member {
    pub id: ContactId,
    pub name: String,
    pub face: Face,
    pub is_self: bool,
    /// What they call themselves in this group.
    pub label: Option<String>,
    pub about: Option<String>,
    pub about_emoji: Option<String>,
}

#[derive(Clone, PartialEq)]
pub struct Pending {
    pub id: ContactId,
    pub name: String,
    pub face: Face,
    /// What an admin can answer.
    pub answers: Vec<Item>,
}

/// A row that can have the focus.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Spot {
    Member(ContactId),
    Pending(ContactId),
}

macro_rules! quiet {
    ($($name:ident),*) => {
        $(impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        })*
    };
}
quiet!(Member, Pending, Spot);

impl<T> Line<T> {
    pub const fn row(&self) -> Option<&T> {
        match self {
            Self::Row(row) => Some(row),
            Self::Heading(..) => None,
        }
    }
}

impl Member {
    /// What a screen reader says for it.
    pub fn says(&self) -> String {
        let you = if self.is_self { " (you)" } else { "" };
        let more = [&self.label, &self.about].into_iter().flatten();
        more.fold(format!("{}{you}", self.name), |all, more| {
            format!("{all}, {more}")
        })
    }
}

impl Members {
    /// Nothing for what is not a group.
    pub fn of(app: &Snowdrop, chat: &ConversationId, order: &TitleOrder) -> Option<Self> {
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let group = look.conversations.get(chat)?;
        if group.kind != ConversationKind::Group {
            return None;
        }
        let me = look.session.self_id();
        let manages = can_manage_group(Some(group), me);
        let requests = if manages {
            group.requesting_member_ids.as_deref()
        } else {
            None
        };
        let asked = requests.unwrap_or_default().iter().map(|id| {
            let answers = [
                ("Approve request from", Glyph::Check, MemberAction::Approve),
                ("Deny request from", Glyph::X, MemberAction::Deny),
            ];
            pending(&look, group, id, &answers)
        });
        let invited = group.pending_member_ids.iter().flatten().map(|id| {
            let revoke = [("Revoke invite for", Glyph::X, MemberAction::Revoke)];
            pending(&look, group, id, if manages { &revoke } else { &[] })
        });
        Some(Self {
            add: can_add_members(Some(group), me).then(|| {
                let add = Modal::Group {
                    chat: chat.clone(),
                    dialog: GroupDialog::AddMembers,
                };
                Item::open("Add members", add).icon(Glyph::UserPlus)
            }),
            people: people(&look, group, order),
            pending: section("Requests", asked.collect())
                .chain(section("Invited", invited.collect()))
                .collect(),
        })
    }

    /// Every row the focus can be on, in order.
    pub fn spots(&self) -> Vec<Spot> {
        let people = self.people.iter().filter_map(Line::row);
        let pending = self.pending.iter().filter_map(Line::row);
        people
            .map(|member| Spot::Member(member.id.clone()))
            .chain(
                pending
                    // The others have nothing to press.
                    .filter(|pending| !pending.answers.is_empty())
                    .map(|pending| Spot::Pending(pending.id.clone())),
            )
            .collect()
    }
}

/// Where the focus goes from a row that is gone: to the next one that is still there. After the
/// last, whoever was let in is followed to their new row; or else it goes to the one before.
pub fn after_gone(before: &[Spot], now: &[Spot], gone: &Spot) -> Option<Spot> {
    let at = before.iter().position(|spot| spot == gone)?;
    let there: HashSet<&Spot> = now.iter().collect();
    let still = |spot: &&Spot| there.contains(spot);
    let let_in = match gone {
        Spot::Pending(who) => Some(Spot::Member(who.clone())),
        Spot::Member(_) => None,
    };
    let next = before[at + 1..].iter().find(still).cloned();
    next.or_else(|| let_in.filter(|spot| there.contains(spot)))
        .or_else(|| before[..at].iter().rev().find(still).cloned())
}

/// Someone never heard of, or not known yet, is still a member.
pub(crate) fn known(look: &Look<'_>, id: &ContactId) -> Rc<Contact> {
    look.contacts.get(id).cloned().unwrap_or_else(|| {
        Rc::new(Contact {
            id: id.clone(),
            name: "Unknown contact".to_owned(),
            color: color_for_id(id.as_str()),
            ..Contact::default()
        })
    })
}

fn section<T>(title: &'static str, rows: Vec<T>) -> impl Iterator<Item = Line<T>> {
    let heading = (!rows.is_empty()).then_some(Line::Heading(title, rows.len()));
    heading.into_iter().chain(rows.into_iter().map(Line::Row))
}

fn people(look: &Look<'_>, group: &Conversation, order: &TitleOrder) -> Vec<Line<Member>> {
    let mut people: Vec<Rc<Contact>> = group.member_ids.iter().map(|id| known(look, id)).collect();
    people.sort_by(|a, b| order.compare(&a.name, &b.name));
    let admins: HashSet<&ContactId> = group.admin_ids.iter().collect();
    let (admins, members): (Vec<_>, Vec<_>) = people
        .iter()
        .partition(|person| admins.contains(&person.id));
    let rows =
        |people: Vec<&Rc<Contact>>| people.into_iter().map(|p| member(look, group, p)).collect();
    section("Admins", rows(admins))
        .chain(section("Members", rows(members)))
        .collect()
}

fn member(look: &Look<'_>, group: &Conversation, contact: &Contact) -> Member {
    let label = group
        .member_labels
        .as_ref()
        .and_then(|labels| labels.get(&contact.id));
    let label = label.map(|label| {
        let parts = [&label.emoji, &label.label].into_iter().flatten();
        parts.map(String::as_str).collect::<Vec<_>>().join(" ")
    });
    Member {
        id: contact.id.clone(),
        name: contact.name.clone(),
        face: Face::of_person(look, contact, Some(&group.id)),
        is_self: contact.is_self,
        label: label.filter(|label| !label.is_empty()),
        about: contact.about.clone().filter(|about| !about.is_empty()),
        about_emoji: contact
            .about_emoji
            .clone()
            .filter(|emoji| !emoji.is_empty()),
    }
}

fn act_on(group: &Conversation, member: &ContactId, action: MemberAction) -> Modal {
    Modal::Group {
        chat: group.id.clone(),
        dialog: GroupDialog::Member {
            member: member.clone(),
            action,
        },
    }
}

fn pending(
    look: &Look<'_>,
    group: &Conversation,
    id: &ContactId,
    answers: &[(&str, Glyph, MemberAction)],
) -> Pending {
    let contact = known(look, id);
    let spoken = strip_bidi_controls(&contact.name);
    let answers = answers.iter().map(|(does, icon, action)| {
        Item::open(&format!("{does} {spoken}"), act_on(group, id, *action)).icon(*icon)
    });
    Pending {
        id: id.clone(),
        answers: answers.collect(),
        face: Face::of_person(look, &contact, Some(&group.id)),
        name: contact.name.clone(),
    }
}

/// The menu of someone in a group.
pub fn member_menu(app: &Snowdrop, chat: &ConversationId, who: &ContactId) -> Vec<Entry> {
    let (contact, admin) = {
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let contact = known(&look, who);
        let group = look.conversations.get(chat);
        // Leaving is something of its own.
        let may =
            !contact.is_self && can_manage_group(group.map(AsRef::as_ref), look.session.self_id());
        let admin = group.filter(|_| may).map(|group| {
            let (label, icon, action) = if group.admin_ids.contains(who) {
                (
                    "Remove as admin",
                    Glyph::ShieldOff,
                    MemberAction::RemoveAdmin,
                )
            } else {
                ("Make admin", Glyph::ShieldCheck, MemberAction::MakeAdmin)
            };
            let remove = act_on(group, who, MemberAction::Remove);
            [
                Item::open(label, act_on(group, who, action)).icon(icon),
                Item::open("Remove from group", remove)
                    .icon(Glyph::UserMinus)
                    .danger(),
            ]
        });
        (contact, admin)
    };
    let mut entries: Vec<Entry> = vec![
        Item::new("Profile", Choice::ShowProfile(who.clone()))
            .icon(Glyph::IdCard)
            .into(),
    ];
    entries.extend(message(&contact).map(Entry::from));
    entries.extend(contact.number.as_ref().map(|number| {
        let copy = Choice::Copy {
            text: format_phone(number),
            what: "phone number",
        };
        Entry::from(Item::new("Copy phone number", copy).icon(Glyph::Copy))
    }));
    entries.extend(safety_number(app, &contact).map(Entry::from));
    if let Some(block) = block(app, &ConversationId::direct(who)) {
        entries.extend([Entry::Separator, block.into()]);
    }
    if let Some(admin) = admin {
        entries.push(Entry::Separator);
        entries.extend(admin.map(Entry::from));
    }
    entries
}

/// Opens the chat with someone else.
pub(crate) fn message(contact: &Contact) -> Option<Item> {
    let open = Choice::Act(Action::OpenChatWith(contact.id.clone()));
    (!contact.is_self).then(|| Item::new("Message", open).icon(Glyph::MessageSquare))
}

pub(crate) fn safety_number(app: &Snowdrop, contact: &Contact) -> Option<Item> {
    (!contact.is_self && app.identities.available()).then(|| {
        Item::open(
            "View safety number",
            Modal::SafetyNumber(contact.id.clone()),
        )
        .icon(Glyph::ShieldCheck)
    })
}
