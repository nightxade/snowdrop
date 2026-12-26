//! Which direct chats there are.
//!
//! signal-cli lists no chats: a direct one is any contact messages were exchanged with, so those
//! seen are remembered per account.
//!
//! A number and an ACI name one person, and which an envelope carries can change. Each pair seen
//! together is recorded, and both resolve to one id: the one that already has activity (so nothing
//! stored need move), else the ACI. The ACI is who someone is and a number only an alias, so a
//! number that now pairs with another ACI has moved: two ACIs never share a chat.

use std::fmt;

use indexmap::{IndexMap, IndexSet};
use serde::de::{MapAccess, SeqAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::identity::is_uuid;

/// JSON with the order of its objects kept: which alias is found first depends on it.
enum Stored {
    Object(IndexMap<String, Stored>),
    Array(Vec<Stored>),
    Text(String),
    Number(f64),
    Other,
}

struct StoredVisitor;

impl<'de> Visitor<'de> for StoredVisitor {
    type Value = Stored;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON")
    }

    fn visit_bool<E>(self, _: bool) -> Result<Stored, E> {
        Ok(Stored::Other)
    }

    fn visit_unit<E>(self) -> Result<Stored, E> {
        Ok(Stored::Other)
    }

    fn visit_f64<E>(self, n: f64) -> Result<Stored, E> {
        Ok(Stored::Number(n))
    }

    #[allow(clippy::cast_precision_loss, reason = "a time is exact as a float")]
    fn visit_i64<E>(self, n: i64) -> Result<Stored, E> {
        Ok(Stored::Number(n as f64))
    }

    #[allow(clippy::cast_precision_loss, reason = "a time is exact as a float")]
    fn visit_u64<E>(self, n: u64) -> Result<Stored, E> {
        Ok(Stored::Number(n as f64))
    }

    fn visit_str<E>(self, text: &str) -> Result<Stored, E> {
        Ok(Stored::Text(text.to_owned()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Stored, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(Stored::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Stored, A::Error> {
        let mut entries = IndexMap::new();
        while let Some((key, value)) = map.next_entry()? {
            entries.insert(key, value);
        }
        Ok(Stored::Object(entries))
    }
}

impl<'de> Deserialize<'de> for Stored {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(StoredVisitor)
    }
}

struct Ordered<'a, V>(&'a IndexMap<String, V>);

impl<V: Serialize> Serialize for Ordered<'_, V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

#[derive(Serialize)]
struct Shape<'a> {
    peers: Ordered<'a, i64>,
    aliases: Ordered<'a, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    moved: Vec<&'a String>,
}

#[derive(Default)]
pub struct DirectPeers {
    /// Chat id to last activity, chosen ids only.
    peers: IndexMap<String, i64>,
    /// Every known number or ACI to the id chosen for it.
    aliases: IndexMap<String, String>,
    /// Numbers that are now someone else's while the old holder's chat is still keyed by them:
    /// that chat is addressed by the holder's ACI, never by the number.
    moved: IndexSet<String>,
    unsaved: bool,
}

impl fmt::Debug for DirectPeers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DirectPeers({} chats)", self.peers.len())
    }
}

#[allow(clippy::cast_possible_truncation, reason = "the cast saturates")]
fn time(value: &Stored) -> Option<i64> {
    match value {
        Stored::Number(n) if n.is_finite() => Some(*n as i64),
        _ => None,
    }
}

impl DirectPeers {
    /// From what [`Self::take_unsaved`] gave. A corrupt entry starts empty: chats come back as
    /// messages arrive.
    pub fn load(stored: Option<&str>) -> Self {
        let mut this = Self::default();
        let parsed = stored.and_then(|s| serde_json::from_str::<Stored>(s).ok());
        let Some(Stored::Object(parsed)) = parsed else {
            return this;
        };
        // Before there were aliases the whole value was the map of peers.
        let peers = match parsed.get("peers") {
            Some(Stored::Object(peers)) => peers,
            _ => &parsed,
        };
        this.peers = peers
            .iter()
            .filter_map(|(id, at)| Some((id.clone(), time(at)?)))
            .collect();
        if let Some(Stored::Object(aliases)) = parsed.get("aliases") {
            this.aliases = aliases
                .iter()
                .filter_map(|(id, to)| match to {
                    Stored::Text(to) => Some((id.clone(), to.clone())),
                    _ => None,
                })
                .collect();
        }
        if let Some(Stored::Array(moved)) = parsed.get("moved") {
            this.moved = moved
                .iter()
                .filter_map(|id| match id {
                    Stored::Text(id) => Some(id.clone()),
                    _ => None,
                })
                .collect();
        }
        this
    }

    /// What to store, if anything changed since this was last asked.
    pub fn take_unsaved(&mut self) -> Option<String> {
        if !std::mem::take(&mut self.unsaved) {
            return None;
        }
        serde_json::to_string(&Shape {
            peers: Ordered(&self.peers),
            aliases: Ordered(&self.aliases),
            moved: self.moved.iter().collect(),
        })
        .ok()
    }

    /// Each chat's id and last activity.
    pub fn entries(&self) -> impl Iterator<Item = (&str, i64)> {
        self.peers.iter().map(|(id, &at)| (id.as_str(), at))
    }

    pub fn has(&self, peer: &str) -> bool {
        self.peers.contains_key(self.resolve(peer))
    }

    /// Where a message for the chat keyed `id` goes: the id, or for a chat keyed by a moved number
    /// the old holder's ACI. `None` when that is not known, so nothing reaches the new owner.
    pub fn address_for<'a>(&'a self, id: &'a str) -> Option<&'a str> {
        if !self.moved.contains(id) {
            return Some(id);
        }
        self.aliases
            .iter()
            .find(|(alias, to)| *to == id && is_uuid(alias))
            .map(|(alias, _)| alias.as_str())
    }

    /// Any known alias of a peer as the id chosen for them.
    pub fn resolve<'a>(&'a self, id: &'a str) -> &'a str {
        self.aliases.get(id).map_or(id, String::as_str)
    }

    fn alias(&self, id: &str) -> Option<&str> {
        self.aliases.get(id).map(String::as_str)
    }

    /// A number and uuid seen together for one peer. When both already have a chat, the more
    /// recently active one is kept and the other entry folded into it: merging what is stored would
    /// mean rewriting ids and quotes, and a second writable chat would send replies astray.
    pub fn learn_pair(&mut self, uuid: Option<&str>, number: Option<&str>) {
        let (Some(uuid), Some(number)) = (uuid, number) else {
            return;
        };
        if uuid.is_empty() || number.is_empty() || uuid == number {
            return;
        }
        let mut changed = false;
        if self.number_moved_to(uuid, number) {
            // A chat keyed by this number keeps the key; the new ACI has its own.
            if self.alias(number) == Some(number) {
                if !self.aliases.contains_key(uuid) {
                    self.aliases.insert(uuid.to_owned(), uuid.to_owned());
                }
                self.moved.insert(number.to_owned());
                self.unsaved = true;
                return;
            }
            self.aliases.shift_remove(number);
            changed = true;
        }
        // The number is back with, or newly paired to, whoever its chat is for.
        changed |= self.moved.shift_remove(number);
        let canonical = self
            .alias(uuid)
            .or_else(|| self.alias(number))
            .unwrap_or_else(|| self.pick(uuid, number))
            .to_owned();
        if self.alias(uuid) == Some(&canonical) && self.alias(number) == Some(&canonical) {
            self.unsaved |= changed;
            return;
        }
        self.aliases.insert(uuid.to_owned(), canonical.clone());
        self.aliases.insert(number.to_owned(), canonical.clone());
        let other = if canonical == uuid { number } else { uuid };
        if let Some(other_at) = self.peers.shift_remove(other) {
            let at = self
                .peers
                .get(&canonical)
                .map_or(other_at, |&at| at.max(other_at));
            self.peers.insert(canonical, at);
        }
        self.unsaved = true;
    }

    /// Whether `number` is bound to an ACI other than `uuid`.
    fn number_moved_to(&self, uuid: &str, number: &str) -> bool {
        let Some(canonical) = self.alias(number) else {
            return false;
        };
        if is_uuid(canonical) {
            return canonical != uuid && self.alias(uuid) != Some(canonical);
        }
        // The chat is keyed by a number: look for the ACI bound to it.
        self.aliases
            .iter()
            .any(|(alias, to)| to == canonical && is_uuid(alias) && alias != uuid)
    }

    /// The one with the later activity, else the uuid.
    fn pick<'a>(&self, uuid: &'a str, number: &'a str) -> &'a str {
        match (self.peers.get(uuid), self.peers.get(number)) {
            (None, Some(_)) => number,
            (Some(by_uuid), Some(by_number)) if by_number > by_uuid => number,
            _ => uuid,
        }
    }

    /// Records activity; true when the peer is new.
    pub fn touch(&mut self, peer: &str, at: i64) -> bool {
        let id = self.resolve(peer).to_owned();
        let before = self.peers.get(&id).copied();
        if before.is_some_and(|before| before >= at) {
            return false;
        }
        self.peers.insert(id, at);
        self.unsaved = true;
        before.is_none()
    }
}
