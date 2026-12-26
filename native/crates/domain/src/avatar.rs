//! Which picture a backend is asked for. Avatars are fetched by reference, only for rows on screen.

use serde::{Deserialize, Serialize};

use crate::ids::{ContactId, ConversationId};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "lowercase")]
pub enum AvatarRef {
    Contact(ContactId),
    Group(ConversationId),
}

impl AvatarRef {
    /// A stable cache key.
    pub fn key(&self) -> String {
        match self {
            Self::Contact(id) => format!("contact:{id}"),
            Self::Group(id) => format!("group:{id}"),
        }
    }
}
