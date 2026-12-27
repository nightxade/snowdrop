//! A chat: what the backend says about it, and what this device keeps about it.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ids::{ContactId, ConversationId, ConversationKind, Millis};
use crate::message::is_false;

/// Who a group setting is open to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GroupPermission {
    EveryMember,
    OnlyAdmins,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupPermissions {
    pub add_member: GroupPermission,
    pub edit_details: GroupPermission,
    /// Only admins: an announcement group.
    pub send_messages: GroupPermission,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMemberLabel {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// The group link as a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupLinkMode {
    Off,
    On,
    /// On, and an admin approves whoever joins.
    Approval,
}

/// Protocol state only. What the user arranges locally is [`LocalState`], so that a backend update
/// cannot overwrite it.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts, not states"
)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub id: ConversationId,
    pub kind: ConversationKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<Arc<str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_version: Option<i64>,
    pub member_ids: Vec<ContactId>,
    pub admin_ids: Vec<ContactId>,
    /// Disappearing messages, in seconds; 0 is off.
    pub expire_timer_sec: u32,
    pub last_activity_at: Millis,
    /// The phone's archived state: seeds the local one for a chat seen for the first time.
    #[serde(default, skip_serializing_if = "is_false")]
    pub history_archived: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub history_has_messages: bool,
    /// The archive could not be read, so the chat is not dropped as empty.
    #[serde(default, skip_serializing_if = "is_false")]
    pub history_unreadable: bool,
    /// A blocked group. A blocked direct chat is its contact's `blocked`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub blocked: bool,
    /// A group we left: kept, read-only.
    #[serde(default, skip_serializing_if = "is_false")]
    pub left: bool,
    // For what follows, absent is "not known", not "nobody".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_member_ids: Option<Vec<ContactId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requesting_member_ids: Option<Vec<ContactId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banned_ids: Option<Vec<ContactId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<GroupPermissions>,
    /// Present only while the link is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite_link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_labels: Option<BTreeMap<ContactId, GroupMemberLabel>>,
}

impl Conversation {
    /// A chat with one person, in which nothing has happened.
    pub fn direct(me: &ContactId, peer: &ContactId, title: impl Into<String>) -> Self {
        Self {
            id: ConversationId::direct(peer),
            kind: ConversationKind::Direct,
            title: title.into(),
            description: None,
            avatar_url: None,
            avatar_version: None,
            member_ids: vec![me.clone(), peer.clone()],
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

    /// A group of which only these members are known.
    pub fn group(id: ConversationId, title: impl Into<String>, members: Vec<ContactId>) -> Self {
        let nobody = ContactId::default();
        Self {
            id,
            kind: ConversationKind::Group,
            member_ids: members,
            ..Self::direct(&nobody, &nobody, title)
        }
    }
}

impl Default for GroupPermissions {
    /// What Signal gives a new group.
    fn default() -> Self {
        Self {
            add_member: GroupPermission::EveryMember,
            edit_details: GroupPermission::EveryMember,
            send_messages: GroupPermission::EveryMember,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MuteState {
    #[default]
    Unmuted,
    Forever,
    Until(Millis),
}

/// Written as `true`, `false` or `{"until": ...}`.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum WrittenMute {
    Flag(bool),
    Until { until: Millis },
}

impl Serialize for MuteState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match *self {
            Self::Unmuted => WrittenMute::Flag(false),
            Self::Forever => WrittenMute::Flag(true),
            Self::Until(until) => WrittenMute::Until { until },
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for MuteState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match WrittenMute::deserialize(deserializer)? {
            WrittenMute::Flag(false) => Self::Unmuted,
            WrittenMute::Flag(true) => Self::Forever,
            WrittenMute::Until { until } => Self::Until(until),
        })
    }
}

/// A mention picked from the list while writing a draft.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftMention {
    pub id: ContactId,
    pub label: String,
}

/// What this device keeps about a chat; never sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalState {
    pub pinned: bool,
    pub muted: MuteState,
    pub archived: bool,
    /// Marked unread by the user, whatever the real count.
    #[serde(default, skip_serializing_if = "is_false")]
    pub marked_unread: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    /// Only these mention; an `@Name` typed by hand is text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_mentions: Option<Vec<DraftMention>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionStatus {
    Connecting,
    Online,
    Offline,
    Error,
}

/// What the interface draws: both halves of a chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationView {
    #[serde(flatten)]
    pub conversation: Conversation,
    #[serde(flatten)]
    pub local: LocalState,
}
