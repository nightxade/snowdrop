//! The plain-text lines for a group change, as every backend words them.

use std::collections::HashSet;

use crate::ContactId;
use crate::conversation::{Conversation, GroupPermission};
use crate::text::strip_bidi_controls;
use crate::time::format_duration;

/// "Disappearing messages", with or without who did it.
pub fn timer_sentence(actor: Option<&str>, seconds: u32) -> String {
    let duration = || format_duration(i64::from(seconds));
    match (actor, seconds) {
        (None, 0) => "Disappearing messages were turned off.".to_owned(),
        (None, _) => format!("Disappearing messages were set to {}.", duration()),
        (Some(who), 0) => format!("{who} turned off disappearing messages."),
        (Some(who), _) => format!("{who} set disappearing messages to {}.", duration()),
    }
}

fn permission_label(permission: GroupPermission) -> &'static str {
    match permission {
        GroupPermission::OnlyAdmins => "\"Only admins.\"",
        GroupPermission::EveryMember => "\"All members.\"",
    }
}

/// Those of `ids` that are not in `without`, in their order.
fn missing<'a>(ids: &'a [ContactId], without: &[ContactId]) -> Vec<&'a ContactId> {
    let without: HashSet<&ContactId> = without.iter().collect();
    ids.iter().filter(|id| !without.contains(id)).collect()
}

/// Lines saying how a group changed. No `actor` words them passively (several people changed
/// things). `mine`: the change is ours, so it can say who was added or removed, where for someone
/// else's the protocol only says who joined or left.
pub fn describe_group_change(
    before: &Conversation,
    after: &Conversation,
    actor: Option<&str>,
    name_of: &dyn Fn(&str) -> String,
    mine: bool,
) -> Vec<String> {
    let mut lines = Vec::new();
    let names = |ids: &[&ContactId]| {
        let names: Vec<String> = ids.iter().map(|id| name_of(id.as_str())).collect();
        names.join(", ")
    };
    let did = |action: String, passive: String| match actor {
        Some(actor) => format!("{actor} {action}"),
        None => passive,
    };
    if before.title != after.title {
        let title = strip_bidi_controls(&after.title);
        lines.push(did(
            format!("changed the group name to \"{title}\"."),
            format!("The group name was changed to \"{title}\"."),
        ));
    }
    let text = |description: &Option<String>| description.clone().unwrap_or_default();
    if text(&before.description) != text(&after.description) {
        let verb = if text(&after.description).is_empty() {
            "removed"
        } else {
            "changed"
        };
        lines.push(did(
            format!("{verb} the group description."),
            format!("The group description was {verb}."),
        ));
    }
    let picture = |group: &Conversation| group.avatar_url.clone().unwrap_or_default();
    if picture(before) != picture(after) {
        let verb = if picture(after).is_empty() {
            "removed"
        } else {
            "changed"
        };
        lines.push(did(
            format!("{verb} the group avatar."),
            format!("The group avatar was {verb}."),
        ));
    }
    if before.expire_timer_sec != after.expire_timer_sec {
        lines.push(timer_sentence(actor, after.expire_timer_sec));
    }
    member_lines(&mut lines, before, after, actor, &names, mine);
    admin_lines(&mut lines, before, after, &names, mine);
    rule_lines(&mut lines, before, after, actor);
    if before.invite_link != after.invite_link {
        let (action, passive) = match (&before.invite_link, &after.invite_link) {
            (None, _) => ("turned on", "turned on"),
            (_, None) => ("turned off", "turned off"),
            _ => ("reset", "reset"),
        };
        lines.push(did(
            format!("{action} the group link."),
            format!("The group link has been {passive}."),
        ));
    }
    lines
}

fn member_lines(
    lines: &mut Vec<String>,
    before: &Conversation,
    after: &Conversation,
    actor: Option<&str>,
    names: &dyn Fn(&[&ContactId]) -> String,
    mine: bool,
) {
    let asked = before.requesting_member_ids.as_deref().unwrap_or_default();
    let new = missing(&after.member_ids, &before.member_ids);
    let (approved, joined): (Vec<_>, Vec<_>) = new.into_iter().partition(|id| asked.contains(id));
    let left = missing(&before.member_ids, &after.member_ids);
    if !approved.is_empty() {
        let who = names(&approved);
        lines.push(match actor {
            _ if mine => format!("You approved a request to join the group from {who}."),
            Some(actor) => format!("{actor} approved a request to join the group from {who}."),
            None => format!("A request to join the group from {who} has been approved."),
        });
    }
    if !joined.is_empty() {
        let who = names(&joined);
        lines.push(if mine {
            format!("You added {who}.")
        } else {
            format!("{who} joined the group.")
        });
    }
    if !left.is_empty() {
        let who = names(&left);
        lines.push(if mine {
            format!("You removed {who}.")
        } else {
            format!("{who} left the group.")
        });
    }
    if let (Some(invited_before), Some(invited_now)) =
        (&before.pending_member_ids, &after.pending_member_ids)
    {
        let invited = missing(invited_now, invited_before);
        // An invitation gone because they joined is not withdrawn.
        let mut withdrawn = missing(invited_before, invited_now);
        withdrawn.retain(|id| !after.member_ids.contains(id));
        if !invited.is_empty() {
            let count = invited.len();
            let (noun, verb) = if count == 1 {
                ("person", "person was")
            } else {
                ("people", "people were")
            };
            lines.push(match actor {
                _ if mine => format!("You invited {} to the group.", names(&invited)),
                Some(actor) => format!("{actor} invited {count} {noun} to the group."),
                None => format!("{count} {verb} invited to the group."),
            });
        }
        if !withdrawn.is_empty() {
            lines.push(if mine {
                let who = names(&withdrawn);
                format!("You revoked an invitation to the group for {who}.")
            } else if withdrawn.len() == 1 {
                "An invitation to the group was withdrawn.".to_owned()
            } else {
                let count = withdrawn.len();
                format!("{count} invitations to the group were withdrawn.")
            });
        }
    }
    if let (Some(asked_before), Some(asked_now)) =
        (&before.requesting_member_ids, &after.requesting_member_ids)
    {
        let newly = missing(asked_now, asked_before);
        let mut turned_away = missing(asked_before, asked_now);
        turned_away.retain(|id| !after.member_ids.contains(id));
        if !newly.is_empty() {
            let who = names(&newly);
            lines.push(format!("{who} requested to join via the group link."));
        }
        if !turned_away.is_empty() {
            let who = names(&turned_away);
            lines.push(if mine {
                format!("You denied a request to join the group from {who}.")
            } else {
                format!("A request to join the group from {who} is no longer pending.")
            });
        }
    }
}

fn admin_lines(
    lines: &mut Vec<String>,
    before: &Conversation,
    after: &Conversation,
    names: &dyn Fn(&[&ContactId]) -> String,
    mine: bool,
) {
    let mut promoted = missing(&after.admin_ids, &before.admin_ids);
    promoted.retain(|id| before.member_ids.contains(id));
    if !promoted.is_empty() {
        let who = names(&promoted);
        let is = if promoted.len() == 1 { "is" } else { "are" };
        lines.push(if mine {
            format!("You made {who} an admin.")
        } else {
            format!("{who} {is} now an admin.")
        });
    }
    let mut demoted = missing(&before.admin_ids, &after.admin_ids);
    demoted.retain(|id| after.member_ids.contains(id));
    if !demoted.is_empty() {
        let who = names(&demoted);
        let is = if demoted.len() == 1 { "is" } else { "are" };
        lines.push(if mine {
            format!("You removed {who} as an admin.")
        } else {
            format!("{who} {is} no longer an admin.")
        });
    }
}

fn rule_lines(
    lines: &mut Vec<String>,
    before: &Conversation,
    after: &Conversation,
    actor: Option<&str>,
) {
    let (Some(old), Some(new)) = (&before.permissions, &after.permissions) else {
        return;
    };
    let by = actor.unwrap_or("An admin");
    if old.edit_details != new.edit_details {
        let to = permission_label(new.edit_details);
        lines.push(format!("{by} changed who can edit group info to {to}"));
    }
    if old.add_member != new.add_member {
        let to = permission_label(new.add_member);
        lines.push(format!(
            "{by} changed who can edit group membership to {to}"
        ));
    }
    if old.send_messages != new.send_messages {
        let rule = if new.send_messages == GroupPermission::OnlyAdmins {
            "only allow admins"
        } else {
            "allow all members"
        };
        lines.push(match actor {
            Some(actor) => {
                format!("{actor} changed the group settings to {rule} to send messages.")
            }
            None => format!("The group was changed to {rule} to send messages."),
        });
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn the_lines_are_the_typescripts() {
        let cases: Value = serde_json::from_str(include_str!("../tests/golden/group_lines.json"))
            .expect("recorded");
        let cases = cases.as_array().expect("a list");
        assert!(cases.len() > 1000);
        let group = |value: &Value| {
            let mut value = value.clone();
            value["id"] = "group:g".into();
            serde_json::from_value::<Conversation>(value).expect("a conversation")
        };
        for case in cases {
            let input = &case["input"];
            let lines = describe_group_change(
                &group(&input["before"]),
                &group(&input["after"]),
                input["actor"].as_str(),
                &|id| id.to_uppercase(),
                input["mine"].as_bool().expect("said"),
            );
            assert_eq!(serde_json::json!(lines), case["output"], "{input}");
        }
    }
}
