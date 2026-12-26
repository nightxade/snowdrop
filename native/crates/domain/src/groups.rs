//! Who may do what in a group, and the limits on its details.

use crate::conversation::{Conversation, GroupPermission, GroupPermissions};
use crate::ids::{ContactId, ConversationKind};
use crate::text::trim;

/// Longest name and description in characters, and in UTF-8 bytes. The byte caps bound what one
/// "character" (a sequence joined without end) can grow to.
pub const MAX_TITLE_GRAPHEMES: usize = 32;
pub const MAX_DESCRIPTION_GRAPHEMES: usize = 480;
pub const MAX_TITLE_BYTES: usize = 1024;
pub const MAX_DESCRIPTION_BYTES: usize = 8192;

/// The group we are in, with our id: not a direct chat, and not a group we left.
fn current<'a>(
    conversation: Option<&'a Conversation>,
    self_id: Option<&'a ContactId>,
) -> Option<(&'a Conversation, &'a ContactId)> {
    conversation
        .filter(|c| c.kind == ConversationKind::Group && !c.left)
        .zip(self_id)
}

pub fn is_group_member(c: Option<&Conversation>, self_id: Option<&ContactId>) -> bool {
    current(c, self_id).is_some_and(|(c, me)| c.member_ids.contains(me))
}

pub fn is_group_admin(c: Option<&Conversation>, self_id: Option<&ContactId>) -> bool {
    current(c, self_id).is_some_and(|(c, me)| c.admin_ids.contains(me))
}

/// Unknown rules count as admins only: a button that wrongly shows costs a failed request, one
/// that wrongly hides is never missed.
fn allowed(
    c: Option<&Conversation>,
    self_id: Option<&ContactId>,
    rule: fn(&GroupPermissions) -> GroupPermission,
) -> bool {
    is_group_member(c, self_id)
        && (is_group_admin(c, self_id)
            || c.and_then(|c| c.permissions.as_ref()).map(rule)
                == Some(GroupPermission::EveryMember))
}

/// Name, photo and description.
pub fn can_edit_group_info(c: Option<&Conversation>, self_id: Option<&ContactId>) -> bool {
    allowed(c, self_id, |p| p.edit_details)
}

pub fn can_add_members(c: Option<&Conversation>, self_id: Option<&ContactId>) -> bool {
    allowed(c, self_id, |p| p.add_member)
}

/// Removing people, making admins, answering requests and the link.
pub fn can_manage_group(c: Option<&Conversation>, self_id: Option<&ContactId>) -> bool {
    is_group_admin(c, self_id)
}

/// Anything that is not a group can be sent to.
pub fn can_send_to_group(c: Option<&Conversation>, self_id: Option<&ContactId>) -> bool {
    let Some(group) = c.filter(|c| c.kind == ConversationKind::Group) else {
        return true;
    };
    let announcement = group
        .permissions
        .is_some_and(|p| p.send_messages == GroupPermission::OnlyAdmins);
    !group.left && (!announcement || is_group_admin(c, self_id))
}

/// Whether leaving needs a new admin first: we are the only one and others are left.
pub fn must_choose_new_admin(c: Option<&Conversation>, self_id: Option<&ContactId>) -> bool {
    is_group_admin(c, self_id)
        && current(c, self_id).is_some_and(|(c, me)| {
            c.member_ids.iter().any(|id| id != me) && !c.admin_ids.iter().any(|id| id != me)
        })
}

/// Text on one line: runs of line breaks become a space, and the ends are trimmed.
pub(crate) fn single_line(text: &str) -> String {
    let mut joined = String::with_capacity(text.len());
    let mut after_break = false;
    for c in text.chars() {
        let is_break = c == '\r' || c == '\n';
        if !is_break {
            joined.push(c);
        } else if !after_break {
            joined.push(' ');
        }
        after_break = is_break;
    }
    trim(&joined).to_owned()
}

pub fn normalize_group_title(text: &str) -> String {
    single_line(text)
}

pub fn normalize_group_description(text: &str) -> &str {
    trim(text)
}
