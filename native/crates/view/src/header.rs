//! The top of an open chat, and what is told about the chat from there.

use std::fmt;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::Feature;
use snowdrop_core::stores::ui::{GroupDialog, Modal};
use snowdrop_domain::conversation::{Conversation, GroupPermission};
use snowdrop_domain::groups::{
    can_add_members, can_edit_group_info, can_manage_group, is_group_member,
};
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::time::format_duration;
use snowdrop_domain::{ContactId, ConversationId};

use crate::face::Face;
use crate::look::Look;
use crate::menu::{Choice, Glyph, Item, block};

#[derive(Clone, PartialEq, Eq)]
pub struct Header {
    pub title: String,
    /// Of a direct chat. A group has a sign in its place.
    pub face: Option<Face>,
    /// The user compared the safety number of this person.
    pub verified: bool,
    pub topic: Option<String>,
    pub timer: Option<Timer>,
    pub has_pins: bool,
}

/// When messages disappear.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timer {
    /// `1w`
    pub short: String,
    pub label: String,
}

/// What is told about a chat, with what can be done there.
#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    pub face: Face,
    pub title: String,
    pub verified: bool,
    /// Its members, or the number of the person.
    pub meta: String,
    pub about: Option<String>,
    pub timer: String,
    /// What is special about it, and what of it.
    pub note: Option<(&'static str, &'static str)>,
    pub safety: Option<Item>,
    /// Only what the user may change.
    pub settings: Vec<Setting>,
    pub copy: Item,
    pub block: Option<Item>,
    pub leave: Option<Item>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub item: Item,
    pub value: Option<&'static str>,
}

impl fmt::Debug for Header {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Header").finish_non_exhaustive()
    }
}

/// Never more than it is: 13 days are `1w`.
fn short_duration(seconds: u32) -> String {
    let units = [(604_800, 'w'), (86_400, 'd'), (3_600, 'h'), (60, 'm')];
    let unit = units.into_iter().find(|(size, _)| seconds >= *size);
    let (size, letter) = unit.unwrap_or((1, 's'));
    format!("{}{letter}", seconds / size)
}

/// The other person of a direct chat, unless it is the user.
fn other<'a>(look: &'a Look<'_>, chat: &Conversation) -> Option<&'a ContactId> {
    let peer = look.peer(chat).filter(|peer| !peer.is_self)?;
    Some(&peer.id)
}

impl Header {
    /// Nothing for a chat that is not known (any more).
    pub fn of(app: &Snowdrop, chat: &ConversationId) -> Option<Self> {
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let chat = look.conversations.get(chat)?;
        let timer = chat.expire_timer_sec;
        let identities = app.stores.identities.get();
        Some(Self {
            title: chat.title.clone(),
            face: (chat.kind == ConversationKind::Direct).then(|| Face::of_chat(&look, chat)),
            verified: other(&look, chat).is_some_and(|peer| identities.is_verified(peer)),
            topic: chat.description.clone().filter(|topic| !topic.is_empty()),
            timer: (timer > 0).then(|| Timer {
                short: short_duration(timer),
                label: format!("Disappearing messages: {}", format_duration(timer.into())),
            }),
            has_pins: app.app().can(Feature::Pins),
        })
    }
}

/// Finds out whether the user verified the person of a direct chat, if that is not known yet.
pub fn ask_for_trust(app: &Snowdrop, chat: &ConversationId) {
    if !app.identities.available() {
        return;
    }
    let peer = {
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let chat = look.conversations.get(chat);
        chat.and_then(|chat| other(&look, chat)).cloned()
    };
    let is_known = |peer: &ContactId| app.stores.identities.get().trust(peer).is_some();
    if let Some(peer) = peer.filter(|peer| !is_known(peer)) {
        let ask = app.identities.refresh_trust(peer);
        app.app().runtime.spawn(ask).detach();
    }
}

impl Details {
    pub fn of(app: &Snowdrop, id: &ConversationId) -> Option<Self> {
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let chat = look.conversations.get(id)?;
        let me = look.session.self_id();
        let peer = look.peer(chat);
        let other = other(&look, chat);
        let is_group = chat.kind == ConversationKind::Group;
        let about = if is_group {
            chat.description.as_ref()
        } else {
            peer.and_then(|peer| peer.about.as_ref())
        };
        let only_admins = chat
            .permissions
            .is_some_and(|p| p.send_messages == GroupPermission::OnlyAdmins);
        let can_change = is_group && app.groups.available();
        let leaves = can_change && is_group_member(Some(chat), me);
        let identities = app.stores.identities.get();
        Some(Self {
            face: Face::of_chat(&look, chat),
            title: chat.title.clone(),
            verified: other.is_some_and(|peer| identities.is_verified(peer)),
            meta: if is_group {
                let members = chat.member_ids.len();
                let s = if members == 1 { "" } else { "s" };
                format!("Group, {members} member{s}")
            } else {
                let number = peer.and_then(|peer| peer.number.clone());
                number.unwrap_or_else(|| "Direct message".to_owned())
            },
            about: about.filter(|about| !about.is_empty()).cloned(),
            timer: format_duration(chat.expire_timer_sec.into()),
            note: if chat.left {
                Some(("Your membership", "You left this group"))
            } else {
                only_admins.then_some(("Who can send messages", "Only admins"))
            },
            safety: other.filter(|_| app.identities.available()).map(|peer| {
                Item::open("View safety number", Modal::SafetyNumber(peer.clone()))
                    .icon(Glyph::ShieldCheck)
            }),
            settings: if can_change {
                settings(chat, me)
            } else {
                Vec::new()
            },
            copy: Item::new(
                "Copy ID",
                Choice::Copy {
                    text: id.to_string(),
                    what: "conversation ID",
                },
            )
            .icon(Glyph::Copy),
            block: block(app, id),
            leave: leaves.then(|| {
                group(id, "Leave group", GroupDialog::Leave)
                    .icon(Glyph::LogOut)
                    .danger()
            }),
        })
    }
}

fn group(chat: &ConversationId, label: &str, dialog: GroupDialog) -> Item {
    let chat = chat.clone();
    Item::open(label, Modal::Group { chat, dialog })
}

fn settings(chat: &Conversation, me: Option<&ContactId>) -> Vec<Setting> {
    let manages = can_manage_group(Some(chat), me);
    let link = if chat.invite_link.is_some() {
        "On"
    } else {
        "Off"
    };
    // Whoever is in the group can copy the link while it is on.
    let shows_link = manages || chat.invite_link.is_some();
    let all = [
        (
            can_edit_group_info(Some(chat), me),
            ("Edit group", GroupDialog::Edit),
            Glyph::Pencil,
            None,
        ),
        (
            can_add_members(Some(chat), me),
            ("Add members", GroupDialog::AddMembers),
            Glyph::UserPlus,
            None,
        ),
        (
            shows_link,
            ("Group link", GroupDialog::Link),
            Glyph::Link,
            Some(link),
        ),
        (
            manages,
            ("Permissions", GroupDialog::Permissions),
            Glyph::Key,
            None,
        ),
    ];
    let shown = all.into_iter().filter(|(may, ..)| *may);
    shown
        .map(|(_, (label, dialog), icon, value)| Setting {
            item: group(&chat.id, label, dialog).icon(icon),
            value,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::short_duration;

    #[test]
    fn a_short_time_never_rounds_up() {
        for (seconds, short) in [
            (30, "30s"),
            (90, "1m"),
            (28_800, "8h"),
            (86_400, "1d"),
            (13 * 86_400, "1w"),
            (28 * 86_400, "4w"),
        ] {
            assert_eq!(short_duration(seconds), short);
        }
    }
}
