//! What may be done, by whom, answers as the TypeScript does.

mod common;

use common::replay;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::editing::{
    can_edit_message, edit_refusal, is_editable_content, is_note_to_self, is_too_old_to_edit,
    is_within_delete_window,
};
use snowdrop_domain::forward::{is_forward_editable, is_forwardable};
use snowdrop_domain::groups::{
    can_add_members, can_edit_group_info, can_manage_group, can_send_to_group, is_group_admin,
    is_group_member, must_choose_new_admin, normalize_group_description, normalize_group_title,
};
use snowdrop_domain::message_actions::{
    ActionFacts, Capabilities, change_refusal, message_permissions, retry_copy, send_refusal,
};
use snowdrop_domain::message_requests::{
    RequestFacts, is_conversation_accepted, is_conversation_blocked, is_trusted_contact,
    message_request_state,
};
use snowdrop_domain::{ContactId, Message};

fn value<T: Serialize>(it: T) -> Value {
    serde_json::to_value(it).expect("plain data")
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Editing {
    message: Message,
    self_id: Option<ContactId>,
    now: i64,
}

#[test]
fn editing_is_the_same() {
    replay("editing", |it: &Editing| {
        let (m, me, now) = (&it.message, it.self_id.as_ref(), it.now);
        json!({
            "note": is_note_to_self(&m.conversation_id, me),
            "content": is_editable_content(m, me, now),
            "edit": can_edit_message(m, me, now),
            "refusal": edit_refusal(m, me, now).map(snowdrop_domain::editing::EditRefusal::message),
            "tooOld": is_too_old_to_edit(m, now, me),
            "deletable": is_within_delete_window(m, now, me),
            "forwardable": is_forwardable(m),
            "forwardEditable": is_forward_editable(m),
            "retry": retry_copy(m),
        })
    });
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Facts {
    self_id: Option<ContactId>,
    conversation: Option<Conversation>,
    accepted: bool,
    blocked: bool,
    capabilities: Capabilities,
    now: i64,
}

#[derive(Debug, Deserialize)]
struct Asking {
    message: Message,
    facts: Facts,
}

#[test]
fn permissions_are_the_same() {
    replay("permissions", |it: &Asking| {
        let facts = &it.facts;
        value(message_permissions(
            &it.message,
            &ActionFacts {
                self_id: facts.self_id.as_ref(),
                conversation: facts.conversation.as_ref(),
                accepted: facts.accepted,
                blocked: facts.blocked,
                capabilities: facts.capabilities,
                now: facts.now,
            },
        ))
    });
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    conversation: Option<Conversation>,
    self_id: Option<ContactId>,
    contacts: Vec<Contact>,
    accepted_here: bool,
}

impl Asked {
    fn contact(&self, id: &str) -> Option<&Contact> {
        self.contacts.iter().find(|c| c.id.as_str() == id)
    }
}

#[test]
fn group_roles_are_the_same() {
    replay("group_roles", |it: &Asked| {
        let (c, me) = (it.conversation.as_ref(), it.self_id.as_ref());
        let lookup = |id: &str| it.contact(id);
        json!({
            "member": is_group_member(c, me),
            "admin": is_group_admin(c, me),
            "editInfo": can_edit_group_info(c, me),
            "addMembers": can_add_members(c, me),
            "manage": can_manage_group(c, me),
            "send": can_send_to_group(c, me),
            "newAdmin": must_choose_new_admin(c, me),
            "sendRefusal": send_refusal(c, &lookup, me).map(snowdrop_domain::message_actions::Refusal::message),
            "changeRefusal": change_refusal(c, &lookup).map(snowdrop_domain::message_actions::Refusal::message),
        })
    });
    replay("group_text", |text: &String| {
        json!({
            "title": normalize_group_title(text),
            "description": normalize_group_description(text),
        })
    });
}

#[test]
fn message_requests_are_the_same() {
    replay("message_requests", |it: &Asked| {
        let c = it.conversation.as_ref().expect("a conversation");
        let lookup = |id: &str| it.contact(id);
        let facts = RequestFacts {
            self_id: it.self_id.as_ref(),
            contact: &lookup,
            accepted_here: it.accepted_here,
        };
        json!({
            "blocked": is_conversation_blocked(c, &lookup),
            "accepted": is_conversation_accepted(c, &facts),
            "state": message_request_state(c, &facts),
            "trusted": it.contacts.iter().map(|c| is_trusted_contact(Some(c))).collect::<Vec<_>>(),
        })
    });
}
