//! Rows of `listContacts` and `listGroups` as contacts and conversations.

use std::collections::{BTreeMap, BTreeSet};

use snowdrop_domain::color::color_for_id;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{
    Conversation, GroupMemberLabel, GroupPermission, GroupPermissions,
};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::text::{strip_invisible, trim};
use snowdrop_domain::{ContactId, ConversationId, ConversationKind};

use crate::wire::{self, MAX_SAFE_INTEGER, MemberAddress, address, clamp_u32};

/// Text another person chose, cleaned once here so that every plain-text place is safe; `None`
/// when nothing visible is left.
fn visible(value: Option<&String>) -> Option<String> {
    let cleaned = strip_invisible(value?);
    Some(trim(&cleaned).to_owned()).filter(|c| !c.is_empty())
}

fn join_name(parts: [Option<&String>; 2]) -> Option<String> {
    let joined = parts
        .into_iter()
        .filter_map(visible)
        .collect::<Vec<_>>()
        .join(" ");
    Some(joined).filter(|j| !j.is_empty())
}

/// A time that changes when the photo may have changed.
#[allow(clippy::cast_possible_truncation, reason = "clamped to what fits")]
fn version(timestamp: f64) -> Option<i64> {
    let kept = timestamp.clamp(-MAX_SAFE_INTEGER, MAX_SAFE_INTEGER);
    Some(kept as i64).filter(|_| timestamp != 0.0)
}

/// Named as Signal names people: nickname, contact name, profile name, number. `None` for a row
/// that names nobody.
pub fn to_contact(c: &wire::Contact, self_id: &ContactId) -> Option<Contact> {
    let id = address(c.uuid.as_ref(), c.number.as_ref(), None).filter(|id| !id.is_empty())?;
    let profile = c.profile.as_ref();
    let part = |field: fn(&wire::Profile) -> Option<&String>| profile.and_then(field);
    let given = part(|p| p.given_name.as_ref());
    let family = part(|p| p.family_name.as_ref());
    let nickname = visible(c.nick_name.as_ref())
        .or_else(|| join_name([c.nick_given_name.as_ref(), c.nick_family_name.as_ref()]));
    let contact_name = visible(c.name.as_ref())
        .or_else(|| join_name([c.given_name.as_ref(), c.family_name.as_ref()]));
    let profile_name = join_name([given, family]);
    let number = c.number.clone().filter(|n| !n.is_empty());
    let name = nickname
        .clone()
        .or_else(|| contact_name.clone())
        .or_else(|| profile_name.clone())
        .or_else(|| number.clone())
        .or_else(|| visible(c.username.as_ref()))
        .unwrap_or_else(|| "Unknown".to_owned());
    let has_avatar = profile.and_then(|p| p.has_avatar) == Some(true);
    Some(Contact {
        id: ContactId::from(id),
        name,
        color: color_for_id(id),
        number,
        profile_name,
        profile_given_name: visible(given),
        profile_family_name: visible(family),
        about: visible(part(|p| p.about.as_ref())),
        about_emoji: visible(part(|p| p.about_emoji.as_ref())),
        avatar_url: None,
        has_avatar,
        avatar_version: profile
            .filter(|_| has_avatar)
            .and_then(|p| p.last_update_timestamp)
            .and_then(version),
        is_self: id == self_id.as_str(),
        blocked: c.is_blocked,
        hidden: c.is_hidden,
        unregistered: c.unregistered,
        profile_sharing: c.profile_sharing,
        // A name from the contact sync is one the user gave; the profile's is the person's own.
        in_contacts: nickname.is_some() || contact_name.is_some(),
    })
}

fn permission(name: Option<&String>) -> GroupPermission {
    if name.is_some_and(|n| n == "ONLY_ADMINS") {
        GroupPermission::OnlyAdmins
    } else {
        GroupPermission::EveryMember
    }
}

pub(crate) fn member_id<'a>(
    uuid: Option<&'a String>,
    number: Option<&'a String>,
) -> Option<&'a str> {
    address(uuid, number, None).filter(|id| !id.is_empty())
}

/// Sorted and without repeats: signal-cli lists these from a set, in no stable order.
fn address_ids(list: &[MemberAddress], resolve: &dyn Fn(&str) -> String) -> Vec<ContactId> {
    let ids: BTreeSet<String> = list
        .iter()
        .filter_map(|a| member_id(a.uuid.as_ref(), a.number.as_ref()))
        .map(resolve)
        .collect();
    ids.into_iter().map(ContactId::from).collect()
}

/// `resolve` gives each member the id their messages come with.
pub fn to_group_conversation(
    g: &wire::Group,
    resolve: &dyn Fn(&str) -> String,
    last_activity_at: Millis,
) -> Conversation {
    let members: Vec<(ContactId, &wire::GroupMember)> = g
        .members
        .iter()
        .filter_map(|m| {
            let id = member_id(m.uuid.as_ref(), m.number.as_ref())?;
            Some((ContactId::from(resolve(id)), m))
        })
        .collect();
    let mut admin_ids: Vec<ContactId> = members
        .iter()
        .filter(|(_, m)| m.is_admin == Some(true))
        .map(|(id, _)| id.clone())
        .collect();
    if admin_ids.is_empty() {
        admin_ids = g
            .admins
            .iter()
            .filter_map(|a| member_id(a.uuid.as_ref(), a.number.as_ref()))
            .map(|id| ContactId::from(resolve(id)))
            .collect();
    }
    let labels: BTreeMap<ContactId, GroupMemberLabel> = members
        .iter()
        .filter_map(|(id, m)| {
            let label = GroupMemberLabel {
                emoji: visible(m.label_emoji.as_ref()),
                label: visible(m.label.as_ref()),
            };
            (label.emoji.is_some() || label.label.is_some()).then(|| (id.clone(), label))
        })
        .collect();
    let rules = [
        &g.permission_add_member,
        &g.permission_edit_details,
        &g.permission_send_message,
    ];
    // Each of these is set only when the daemon reported it, so that an older one reads as "not
    // known" rather than "no pending invites".
    let ids = |list: Option<&Vec<MemberAddress>>| list.map(|l| address_ids(l, resolve));
    Conversation {
        id: ConversationId::group(&g.id),
        kind: ConversationKind::Group,
        title: visible(g.name.as_ref()).unwrap_or_else(|| "Unnamed group".to_owned()),
        description: visible(g.description.as_ref()),
        avatar_url: None,
        avatar_version: None,
        member_ids: members.into_iter().map(|(id, _)| id).collect(),
        admin_ids,
        expire_timer_sec: clamp_u32(g.message_expiration_time),
        last_activity_at,
        history_archived: false,
        history_has_messages: false,
        history_unreadable: false,
        blocked: g.is_blocked,
        left: false,
        pending_member_ids: ids(g.pending_members.as_ref()),
        requesting_member_ids: ids(g.requesting_members.as_ref()),
        banned_ids: ids(g.banned.as_ref()),
        permissions: rules
            .iter()
            .any(|r| r.as_ref().is_some_and(|r| !r.is_empty()))
            .then(|| GroupPermissions {
                add_member: permission(rules[0].as_ref()),
                edit_details: permission(rules[1].as_ref()),
                send_messages: permission(rules[2].as_ref()),
            }),
        invite_link: g.group_invite_link.clone().filter(|l| !l.is_empty()),
        member_labels: (!labels.is_empty()).then_some(labels),
    }
}

pub fn to_direct_conversation(
    peer: &ContactId,
    self_id: &ContactId,
    contact: Option<&Contact>,
    expire_timer_sec: u32,
    last_activity_at: Millis,
) -> Conversation {
    let note_to_self = peer == self_id;
    Conversation {
        id: ConversationId::direct(peer),
        kind: ConversationKind::Direct,
        title: if note_to_self {
            "Note to Self".to_owned()
        } else {
            contact.map_or_else(|| peer.to_string(), |c| c.name.clone())
        },
        description: None,
        avatar_url: None,
        avatar_version: None,
        member_ids: if note_to_self {
            vec![self_id.clone()]
        } else {
            vec![self_id.clone(), peer.clone()]
        },
        admin_ids: Vec::new(),
        expire_timer_sec,
        last_activity_at,
        history_archived: false,
        history_has_messages: false,
        history_unreadable: false,
        blocked: false,
        left: false,
        pending_member_ids: None,
        requesting_member_ids: None,
        banned_ids: None,
        permissions: None,
        invite_link: None,
        member_labels: None,
    }
}
