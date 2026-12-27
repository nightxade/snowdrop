//! Identifiers.
//!
//! Everything is addressed by strings on the wire. A type for each keeps a contact id from being
//! passed where a conversation id is wanted. Build them with the constructors here.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Milliseconds since the Unix epoch.
pub type Millis = i64;

/// The largest whole number JavaScript and JSON readers keep exact; no real timestamp is near it.
const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;

macro_rules! string_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }
    };
}

/// A message's place in arrival order. Not a whole number: history placed between two messages
/// takes a fraction, and backfill goes below zero. Always finite, and never -0.0.
#[derive(Clone, Copy, Debug)]
pub struct Seq(f64);

impl Seq {
    pub fn new(value: f64) -> Option<Self> {
        // Adding 0.0 turns -0.0 into 0.0.
        value.is_finite().then_some(Self(value + 0.0))
    }

    pub fn get(self) -> f64 {
        self.0
    }
}

impl From<i32> for Seq {
    fn from(value: i32) -> Self {
        Self(f64::from(value))
    }
}

impl PartialEq for Seq {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Seq {}

impl Ord for Seq {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

impl PartialOrd for Seq {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for Seq {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_bits().hash(state);
    }
}

/// A whole value is written as a whole number, as JavaScript writes it.
impl Serialize for Seq {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "only for whole values JSON keeps exact"
        )]
        if self.0.fract() == 0.0 && self.0.abs() <= MAX_SAFE_INTEGER as f64 {
            serializer.serialize_i64(self.0 as i64)
        } else {
            serializer.serialize_f64(self.0)
        }
    }
}

impl<'de> Deserialize<'de> for Seq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(f64::deserialize(deserializer)?)
            .ok_or_else(|| D::Error::custom("a seq that is not finite"))
    }
}

string_id! {
    /// A person: their ACI (a UUID) when known, otherwise their E.164 number.
    ContactId
}

string_id! {
    /// `dm:<contact id>` or `group:<base64 group id>`.
    ConversationId
}

string_id! {
    /// `<author>:<sent at>`: the pair Signal knows a message by on every device, so what edits,
    /// reactions, deletions and quotes point at. A message not yet acknowledged is
    /// `pending:<nonce>`.
    MessageId
}

impl From<String> for ContactId {
    fn from(id: String) -> Self {
        Self(id)
    }
}

impl From<&str> for ContactId {
    fn from(id: &str) -> Self {
        Self(id.to_owned())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConversationKind {
    Direct,
    Group,
}

impl ConversationId {
    pub fn direct(peer: &ContactId) -> Self {
        Self(format!("dm:{peer}"))
    }

    pub fn group(group_id: &str) -> Self {
        Self(format!("group:{group_id}"))
    }

    /// Reads an id from outside (storage, a plugin); `None` if it is not one.
    pub fn parse(value: &str) -> Option<Self> {
        split_conversation(value).map(|_| Self(value.to_owned()))
    }

    /// What kind of chat this is, and the contact or group id in it.
    pub fn parts(&self) -> Option<(ConversationKind, &str)> {
        split_conversation(&self.0)
    }
}

fn split_conversation(value: &str) -> Option<(ConversationKind, &str)> {
    let (kind, target) = if let Some(peer) = value.strip_prefix("dm:") {
        (ConversationKind::Direct, peer)
    } else {
        (ConversationKind::Group, value.strip_prefix("group:")?)
    };
    (!target.is_empty()).then_some((kind, target))
}

impl MessageId {
    pub fn new(author: &ContactId, sent_at: Millis) -> Self {
        Self(format!("{author}:{sent_at}"))
    }

    /// The id of a one-line system message (a group change, a timer). It is written for the same
    /// author and time as the envelope that caused it, which may carry a real message too: `kind`
    /// keeps the two apart, and receiving the envelope again still gives the same id.
    pub fn system(author: &ContactId, sent_at: Millis, kind: &str) -> Self {
        Self(format!("{author}:{sent_at}:sys:{kind}"))
    }

    pub fn pending(nonce: &str) -> Self {
        Self(format!("pending:{nonce}"))
    }

    pub fn is_pending(&self) -> bool {
        self.0.starts_with("pending:")
    }

    /// The nonce of a message still being sent.
    pub fn nonce(&self) -> Option<&str> {
        self.0.strip_prefix("pending:")
    }

    /// The author and send time in the id (for a system line, those of its envelope).
    pub fn parts(&self) -> Option<(ContactId, Millis)> {
        let id = match self.0.rsplit_once(':') {
            Some((head, _)) if head.ends_with(":sys") => &head[..head.len() - ":sys".len()],
            _ => &self.0,
        };
        let (author, sent_at) = id.rsplit_once(':')?;
        let sent_at: Millis = sent_at.parse().ok()?;
        (!author.is_empty() && sent_at.abs() <= MAX_SAFE_INTEGER)
            .then(|| (ContactId::from(author), sent_at))
    }
}
