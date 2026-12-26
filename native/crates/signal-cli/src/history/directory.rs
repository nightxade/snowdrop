//! Who and which chats an archive's numbers stand for, kept while chats are paged on demand.

use std::collections::HashMap;
use std::fmt;
use std::sync::OnceLock;

use indexmap::{IndexMap, IndexSet};
use serde_json::Value;
use snowdrop_core::error::Result;
use snowdrop_domain::color::color_for_id;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::{ContactId, ConversationId, ConversationKind};

use super::record::{
    Record, backup_uuid, decimal_of, invalid, name, part, part_or_empty, records, text, timestamp,
};
use crate::wire::clamp_u32;

enum Destination {
    Person {
        id: ContactId,
        contact: Option<Box<Contact>>,
    },
    Group(Box<Conversation>),
}

pub struct BackupDirectory {
    self_id: ContactId,
    recipients: IndexMap<String, Destination>,
    chats: IndexMap<String, Record>,
    /// Conversation to chat, built on first use and dropped when the directory changes.
    chat_ids: OnceLock<HashMap<ConversationId, String>>,
}

impl fmt::Debug for BackupDirectory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BackupDirectory({} chats)", self.chats.len())
    }
}

fn conversation_of(
    id: ConversationId,
    kind: ConversationKind,
    title: String,
    member_ids: Vec<ContactId>,
) -> Conversation {
    Conversation {
        id,
        kind,
        title,
        description: None,
        avatar_url: None,
        avatar_version: None,
        member_ids,
        admin_ids: Vec::new(),
        expire_timer_sec: 0,
        last_activity_at: 0,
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

fn group(record: &Record, group_id: &str, resolve: &dyn Fn(&str) -> String) -> Conversation {
    let snapshot = part_or_empty(record, "snapshot");
    let members: Vec<(ContactId, bool)> = records(snapshot, "members")
        .filter_map(|member| {
            let aci = backup_uuid(member.get("userId"))?;
            Some((
                ContactId::from(resolve(&aci)),
                text(member, "role") == "ADMINISTRATOR",
            ))
        })
        .collect();
    let title = name(part_or_empty(snapshot, "title"), ["title"]);
    let mut group = conversation_of(
        ConversationId::group(group_id),
        ConversationKind::Group,
        if title.is_empty() {
            "Unnamed group".to_owned()
        } else {
            title
        },
        members.iter().map(|(id, _)| id.clone()).collect(),
    );
    let description = text(part_or_empty(snapshot, "description"), "descriptionText");
    group.description = Some(description.to_owned()).filter(|d| !d.is_empty());
    group.admin_ids = members
        .into_iter()
        .filter_map(|(id, admin)| admin.then_some(id))
        .collect();
    group.blocked = record.get("blocked") == Some(&Value::Bool(true));
    group
}

fn person(
    value: &Record,
    resolve: &dyn Fn(&str) -> String,
) -> Result<Option<(ContactId, Contact)>> {
    let flag = |key| value.get(key) == Some(&Value::Bool(true));
    let number = match value.get("e164") {
        None => None,
        Some(Value::String(zero)) if zero == "0" => None,
        Some(_) => Some(format!("+{}", decimal_of(value, "e164")?)),
    };
    let address = backup_uuid(value.get("aci"))
        .or_else(|| number.clone())
        .or_else(|| backup_uuid(value.get("pni")).map(|pni| format!("PNI:{pni}")));
    let Some(address) = address else {
        return Ok(None);
    };
    let id = ContactId::from(resolve(&address));
    let profile_name = name(value, ["profileGivenName", "profileFamilyName"]);
    let saved = [
        name(part_or_empty(value, "nickname"), ["given", "family"]),
        name(value, ["systemNickname"]),
        name(value, ["systemGivenName", "systemFamilyName"]),
    ]
    .into_iter()
    .find(|n| !n.is_empty());
    let shown = saved
        .clone()
        .or_else(|| Some(profile_name.clone()).filter(|n| !n.is_empty()))
        .or_else(|| number.clone())
        .or_else(|| Some(text(value, "username").to_owned()).filter(|n| !n.is_empty()))
        .unwrap_or_else(|| "Unknown".to_owned());
    let contact = Contact {
        id: id.clone(),
        name: shown,
        color: color_for_id(id.as_str()),
        number,
        profile_name: Some(profile_name).filter(|n| !n.is_empty()),
        profile_given_name: None,
        profile_family_name: None,
        about: None,
        about_emoji: None,
        avatar_url: None,
        has_avatar: false,
        avatar_version: None,
        is_self: false,
        blocked: flag("blocked"),
        hidden: matches!(
            text(value, "visibility"),
            "HIDDEN" | "HIDDEN_MESSAGE_REQUEST"
        ),
        unregistered: part(value, "notRegistered").is_some(),
        profile_sharing: flag("profileSharing"),
        in_contacts: saved.is_some(),
    };
    Ok(Some((id, contact)))
}

impl BackupDirectory {
    pub fn new(self_id: ContactId) -> Self {
        Self {
            self_id,
            recipients: IndexMap::new(),
            chats: IndexMap::new(),
            chat_ids: OnceLock::new(),
        }
    }

    /// Takes in one frame of the archive's directory: a recipient, a chat or both.
    pub fn add(&mut self, frame: &Value, resolve: &dyn Fn(&str) -> String) -> Result<()> {
        self.chat_ids.take();
        let Some(frame) = frame.as_object() else {
            return Ok(());
        };
        if let Some(recipient) = part(frame, "recipient") {
            let number = decimal_of(recipient, "id")?;
            let destination = if part(recipient, "self").is_some() {
                Destination::Person {
                    id: self.self_id.clone(),
                    contact: None,
                }
            } else if let Some(value) = part(recipient, "contact") {
                let Some((id, contact)) = person(value, resolve)? else {
                    return Ok(());
                };
                Destination::Person {
                    id,
                    contact: Some(Box::new(contact)),
                }
            } else if let Some(value) = part(recipient, "group") {
                let group_id = text(frame, "signalGroupId");
                if group_id.is_empty() {
                    return Err(invalid("directory is missing a derived Signal group id"));
                }
                Destination::Group(Box::new(group(value, group_id, resolve)))
            } else {
                return self.add_chat(frame);
            };
            self.recipients.insert(number, destination);
        }
        self.add_chat(frame)
    }

    fn add_chat(&mut self, frame: &Record) -> Result<()> {
        if let Some(chat) = part(frame, "chat") {
            self.chats.insert(decimal_of(chat, "id")?, chat.clone());
        }
        Ok(())
    }

    /// The person a recipient number stands for; `None` for a group or an unknown one.
    pub fn author(&self, recipient: &str) -> Option<&ContactId> {
        match self.recipients.get(recipient)? {
            Destination::Person { id, .. } => Some(id),
            Destination::Group(_) => None,
        }
    }

    pub fn contacts(&self) -> Vec<Contact> {
        let mut found = IndexMap::new();
        for destination in self.recipients.values() {
            if let Destination::Person {
                contact: Some(contact),
                ..
            } = destination
            {
                found.insert(&contact.id, contact);
            }
        }
        found.values().map(|&c| Contact::clone(c)).collect()
    }

    pub fn conversation(&self, chat_id: &str) -> Result<Option<Conversation>> {
        let Some(chat) = self.chats.get(chat_id) else {
            return Ok(None);
        };
        let Some(destination) = self.recipients.get(&decimal_of(chat, "recipientId")?) else {
            return Ok(None);
        };
        let millis = timestamp(chat.get("expirationTimerMs"))?;
        let mut conversation = match destination {
            Destination::Group(group) => Conversation::clone(group),
            Destination::Person { id, contact } => {
                let title = if *id == self.self_id {
                    "Note to self".to_owned()
                } else {
                    contact
                        .as_ref()
                        .map_or_else(|| "Unknown".to_owned(), |c| c.name.clone())
                };
                let members: IndexSet<&ContactId> = [&self.self_id, id].into();
                conversation_of(
                    ConversationId::direct(id),
                    ConversationKind::Direct,
                    title,
                    members.into_iter().cloned().collect(),
                )
            }
        };
        #[allow(clippy::cast_precision_loss, reason = "a timer is far below the limit")]
        let seconds = (millis / 1000) as f64;
        conversation.expire_timer_sec = clamp_u32(seconds);
        // The phone's archived flag rides along, to seed our own once.
        conversation.history_archived = chat.get("archived") == Some(&Value::Bool(true));
        Ok(Some(conversation))
    }

    pub fn conversations(&self) -> Result<Vec<Conversation>> {
        self.chats
            .keys()
            .filter_map(|id| self.conversation(id).transpose())
            .collect()
    }

    /// The archive's chat for a conversation: the first, if there are several.
    pub fn chat_id(&self, conversation: &ConversationId) -> Result<Option<&str>> {
        let ids = if let Some(ids) = self.chat_ids.get() {
            ids
        } else {
            let mut ids = HashMap::new();
            for chat_id in self.chats.keys() {
                if let Some(found) = self.conversation(chat_id)? {
                    ids.entry(found.id).or_insert_with(|| chat_id.clone());
                }
            }
            self.chat_ids.get_or_init(|| ids)
        };
        Ok(ids.get(conversation).map(String::as_str))
    }

    /// Whose history this is.
    pub fn self_id(&self) -> &ContactId {
        &self.self_id
    }
}
