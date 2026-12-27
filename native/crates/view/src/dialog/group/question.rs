//! What is asked before an admin changes who is in a group, and before the user leaves one.

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::GroupChange;
use snowdrop_core::stores::ui::{GroupDialog, MemberAction, Modal};
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::groups::must_choose_new_admin;
use snowdrop_domain::text::strip_bidi_controls;
use snowdrop_domain::{ContactId, ConversationId};

use super::Access;
use crate::dialog::Question;

pub const NOT_CHANGEABLE: &str = "You can no longer change this group.";

/// Whether an action still makes sense for that person, as the group is now.
fn applies(group: &Conversation, who: &ContactId, action: MemberAction) -> bool {
    let is_in = |ids: &Option<Vec<ContactId>>| ids.as_ref().is_some_and(|ids| ids.contains(who));
    let is_member = group.member_ids.contains(who);
    let is_admin = group.admin_ids.contains(who);
    match action {
        MemberAction::Remove => is_member,
        MemberAction::MakeAdmin => is_member && !is_admin,
        MemberAction::RemoveAdmin => is_member && is_admin,
        MemberAction::Approve | MemberAction::Deny => is_in(&group.requesting_member_ids),
        MemberAction::Revoke => is_in(&group.pending_member_ids),
    }
}

const fn gone(action: MemberAction) -> &'static str {
    match action {
        MemberAction::Remove => "That person is no longer in this group.",
        MemberAction::MakeAdmin => {
            "That person is no longer in this group, or is already an admin."
        }
        MemberAction::RemoveAdmin => {
            "That person is no longer in this group, or is no longer an admin."
        }
        MemberAction::Approve | MemberAction::Deny => "That request is no longer there.",
        MemberAction::Revoke => "That invite is no longer there.",
    }
}

/// Why what a dialog about a group is for cannot be done now, if it cannot.
pub fn why_not(app: &Snowdrop, modal: &Modal) -> Option<&'static str> {
    let Modal::Group { chat, dialog } = modal else {
        return None;
    };
    let access = Access::of(app, chat);
    let can = |right: fn(&Access) -> bool| access.as_ref().is_some_and(right);
    let (possible, otherwise) = match dialog {
        GroupDialog::Edit => (can(|a| a.can_edit), NOT_CHANGEABLE),
        GroupDialog::AddMembers => (can(|a| a.can_add), NOT_CHANGEABLE),
        GroupDialog::Link | GroupDialog::Permissions => (can(|a| a.can_manage), NOT_CHANGEABLE),
        GroupDialog::Leave => (can(|a| a.is_member), "You are no longer in this group."),
        GroupDialog::Member { member, action } => match &access {
            Some(access) if access.can_manage => {
                (applies(&access.group, member, *action), gone(*action))
            }
            _ => (false, NOT_CHANGEABLE),
        },
    };
    (!possible).then_some(otherwise)
}

pub(in crate::dialog) fn of_group(
    app: &Snowdrop,
    chat: &ConversationId,
    dialog: &GroupDialog,
) -> Option<Question> {
    let access = Access::of(app, chat)?;
    let group = strip_bidi_controls(&access.group.title);
    let (member, action) = match dialog {
        GroupDialog::Leave => return Some(leave(app, &access, &group)),
        GroupDialog::Member { member, action } => (member, *action),
        _ => return None,
    };
    let contacts = app.stores.contacts.get();
    let who = strip_bidi_controls(contacts.display_name(member));
    let (title, body, confirm, busy, danger) = match action {
        MemberAction::Remove => (
            format!("Remove {who} from the group?"),
            format!("{who} will be removed from “{group}”."),
            "Remove from group",
            "Removing…",
            true,
        ),
        MemberAction::MakeAdmin => (
            format!("Make {who} an admin?"),
            format!("{who} will be able to edit this group and its members."),
            "Make admin",
            "Saving…",
            false,
        ),
        MemberAction::RemoveAdmin => (
            format!("Remove {who} as admin?"),
            format!("{who} will stay in the group but can no longer manage it."),
            "Remove as admin",
            "Saving…",
            true,
        ),
        MemberAction::Approve => (
            format!("Approve request from {who}?"),
            format!("{who} will join “{group}” and see new messages."),
            "Approve request",
            "Approving…",
            false,
        ),
        MemberAction::Deny => (
            format!("Deny request from {who}?"),
            format!("{who} will not join “{group}”."),
            "Deny request",
            "Denying…",
            true,
        ),
        MemberAction::Revoke => (
            format!("Revoke the invite for {who}?"),
            format!("{who} will no longer be able to join “{group}” with that invite."),
            "Revoke invite",
            "Revoking…",
            true,
        ),
    };
    Some(Question {
        title,
        body,
        confirm,
        busy,
        danger,
        careful: danger,
        refused: !access.can_manage || !applies(&access.group, member, action),
        about: None,
        needs_admin: false,
    })
}

fn leave(app: &Snowdrop, access: &Access, group: &str) -> Question {
    let session = app.stores.session.get();
    let needs_admin = must_choose_new_admin(Some(&access.group), session.self_id());
    let body = if needs_admin {
        "You are the only admin. Before you leave, choose at least one new admin for this group."
    } else {
        "You will no longer be able to send or receive messages in this group."
    };
    Question {
        title: format!("Leave “{group}”?"),
        body: body.to_owned(),
        confirm: "Leave group",
        busy: "Leaving…",
        danger: true,
        careful: true,
        refused: false,
        about: None,
        needs_admin,
    }
}

/// Does what was asked about. `admins` are who the group is left to.
pub(in crate::dialog) async fn answer(
    app: &Snowdrop,
    chat: &ConversationId,
    dialog: GroupDialog,
    admins: Vec<ContactId>,
) -> Result<(), String> {
    let done = match dialog {
        GroupDialog::Leave => app.groups.leave(chat, admins).await,
        GroupDialog::Member { member, action } => {
            let who = vec![member];
            let same = GroupChange::default();
            let change = match action {
                MemberAction::Remove | MemberAction::Deny | MemberAction::Revoke => GroupChange {
                    remove_members: who,
                    ..same
                },
                MemberAction::MakeAdmin => GroupChange {
                    add_admins: who,
                    ..same
                },
                MemberAction::RemoveAdmin => GroupChange {
                    remove_admins: who,
                    ..same
                },
                MemberAction::Approve => GroupChange {
                    add_members: who,
                    ..same
                },
            };
            app.groups.update(chat, change).await
        }
        _ => Ok(()),
    };
    done.map_err(|why| why.to_string())
}
