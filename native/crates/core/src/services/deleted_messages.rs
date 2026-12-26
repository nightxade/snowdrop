//! What the user deleted for themselves, here or on another of their devices, that the phone's
//! history archive still holds. The archive is a snapshot with no deletion marker, so without
//! this record a deleted message comes back the next time something pages or imports it.
//!
//! Kept are the ids of deleted messages, of expired ones and of those a chat delete removed (in
//! lists of their own, so none pushes another out), and per chat a "cleared up to sent time T"
//! mark. Archive writes consult all of it ([`DeletedMessages::keep`]); live messages only the ids
//! ([`DeletedMessages::is_tombstoned`]), so a live message is never held back by a chat's mark,
//! which another sender's clock can sit below.

use std::cell::{RefCell, RefMut};
use std::fmt;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use serde::Deserialize;
use serde::de::value::{Error, StrDeserializer};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ConversationId, Message, MessageId};

use crate::records::{self, Json, Records, Schema};
use crate::runtime::Runtime;

/// The record is `{DELETED_MESSAGES_KEY_PREFIX}:{scope}`.
pub const DELETED_MESSAGES_KEY_PREFIX: &str = "snowdrop.deleted";

// The record is one value, rewritten whole on every change, in storage with a quota of about
// 5 MB. These three keep it near 920 KB at its fullest.

/// Single messages the user deleted.
pub const MAX_DELETED_MESSAGES: usize = 7_500;
/// Messages that expired.
pub const MAX_EXPIRED_MESSAGES: usize = 2_500;
/// Messages a chat delete removed.
pub const MAX_CHAT_TOMBSTONES: usize = 2_500;

/// How far past this device's clock a stored mark may be before it counts as nonsense.
const MARK_FUTURE_SLACK: Millis = 24 * 60 * 60 * 1000;

#[derive(Default)]
struct Data {
    /// Oldest first, as are the two other lists.
    ids: IndexSet<MessageId>,
    expired: IndexSet<MessageId>,
    chats: IndexSet<MessageId>,
    /// Chat to the sent time everything up to which is gone.
    cleared: IndexMap<String, Millis>,
    /// Chat to when its mark was written; a mark is never later.
    cleared_at: IndexMap<String, Millis>,
}

impl Data {
    fn has(&self, id: &MessageId) -> bool {
        self.ids.contains(id) || self.expired.contains(id) || self.chats.contains(id)
    }

    fn is_deleted(&self, message: &Message) -> bool {
        self.has(&message.id)
            || self
                .cleared
                .get(message.conversation_id.as_str())
                .is_some_and(|&at| message.sent_at <= at)
    }

    fn is_empty(&self) -> bool {
        self.ids.is_empty()
            && self.expired.is_empty()
            && self.chats.is_empty()
            && self.cleared.is_empty()
    }

    /// A mark is a sent time, a sender's clock, so it is never trusted past when it was written.
    /// This device's clock never lowers a mark that has a write time: it may be slow at this
    /// load. Without one, a mark more than a day ahead is clamped to now. True if anything
    /// changed.
    fn normalise_marks(&mut self, now: Millis) -> bool {
        let mut changed = false;
        let marks: Vec<(String, Millis)> = self
            .cleared
            .iter()
            .map(|(chat, &at)| (chat.clone(), at))
            .collect();
        for (chat, mark) in marks {
            let wrote = self.cleared_at.get(&chat).copied();
            let limit = wrote.unwrap_or(if mark > now.saturating_add(MARK_FUTURE_SLACK) {
                now
            } else {
                mark
            });
            let kept = mark.min(limit);
            if wrote.is_none() {
                self.cleared_at.insert(chat.clone(), kept);
                changed = true;
            }
            if mark != kept {
                self.cleared.insert(chat, kept);
                changed = true;
            }
        }
        changed
    }
}

struct Record(String);

impl Schema for Record {
    type Data = Data;

    fn key(&self) -> &str {
        &self.0
    }

    /// Version 1 had only `ids`; they stay the user's deletes and nothing needs rewriting.
    fn version(&self) -> u32 {
        2
    }

    fn defaults(&self) -> Data {
        Data::default()
    }

    fn parse(&self, data: Json) -> Option<Data> {
        data.as_object()?;
        Some(Data {
            ids: id_list(&data, "ids", MAX_DELETED_MESSAGES),
            expired: id_list(&data, "expired", MAX_EXPIRED_MESSAGES),
            chats: id_list(&data, "chats", MAX_CHAT_TOMBSTONES),
            cleared: marks(&data, "cleared"),
            cleared_at: marks(&data, "clearedAt"),
        })
    }

    fn write(&self, data: &Data) -> Json {
        let ids = |list: &IndexSet<MessageId>| Json::array(list.iter().map(MessageId::as_str));
        let marks = |map: &IndexMap<String, Millis>| {
            Json::object(map.iter().map(|(k, &at)| (k.clone(), Json::from(at))))
        };
        let [ids, expired, chats] = [&data.ids, &data.expired, &data.chats].map(ids);
        let [cleared, cleared_at] = [&data.cleared, &data.cleared_at].map(marks);
        Json::object([
            ("ids", ids),
            ("expired", expired),
            ("cleared", cleared),
            ("clearedAt", cleared_at),
            ("chats", chats),
        ])
    }
}

/// The last `max` non-empty strings of a list.
fn id_list(data: &Json, key: &str, max: usize) -> IndexSet<MessageId> {
    let listed = data.get(key).and_then(Json::as_array).unwrap_or_default();
    let ids: Vec<&str> = listed
        .iter()
        .filter_map(Json::as_str)
        .filter(|id| !id.is_empty())
        .collect();
    ids[ids.len().saturating_sub(max)..]
        .iter()
        .filter_map(|&id| {
            // The id types are only made from what they are read as.
            MessageId::deserialize(StrDeserializer::<Error>::new(id)).ok()
        })
        .collect()
}

fn marks(data: &Json, key: &str) -> IndexMap<String, Millis> {
    let held = data.get(key).and_then(Json::as_object);
    held.into_iter()
        .flatten()
        .filter_map(|(chat, at)| {
            let at = at.as_f64().filter(|at| at.is_finite() && *at > 0.0)?;
            #[allow(
                clippy::cast_possible_truncation,
                reason = "milliseconds fit, and a fraction is not a time"
            )]
            let at = at as Millis;
            Some((chat.clone(), at))
        })
        .collect()
}

/// Drops the oldest past `max`.
fn bound(list: &mut IndexSet<MessageId>, max: usize) {
    let over = list.len().saturating_sub(max);
    if over > 0 {
        list.drain(..over);
    }
}

struct Cache {
    key: String,
    /// The stored text the data was read from or written as.
    raw: Option<String>,
    data: Data,
}

struct Inner {
    records: Rc<dyn Records>,
    scope: Box<dyn Fn() -> String>,
    runtime: Runtime,
    cache: RefCell<Option<Cache>>,
}

#[derive(Clone)]
pub struct DeletedMessages(Rc<Inner>);

impl fmt::Debug for DeletedMessages {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeletedMessages").finish_non_exhaustive()
    }
}

impl DeletedMessages {
    pub fn new(
        records: Rc<dyn Records>,
        scope: impl Fn() -> String + 'static,
        runtime: Runtime,
    ) -> Self {
        Self(Rc::new(Inner {
            records,
            scope: Box::new(scope),
            runtime,
            cache: RefCell::default(),
        }))
    }

    /// The record as stored now; read again only when the stored text changed (a sign-out,
    /// another scope).
    fn load(&self) -> RefMut<'_, Cache> {
        let inner = &self.0;
        let key = format!("{DELETED_MESSAGES_KEY_PREFIX}:{}", (inner.scope)());
        let raw = inner.records.get(&key);
        let mut cache = inner.cache.borrow_mut();
        let stale = !matches!(&*cache, Some(held) if held.key == key && held.raw == raw);
        if stale {
            *cache = None;
        }
        RefMut::map(cache, |cache| {
            cache.get_or_insert_with(|| {
                let record = Record(key);
                let data = records::load(&*inner.records, &record).data;
                let mut read = Cache {
                    key: record.0,
                    raw,
                    data,
                };
                if read.data.normalise_marks(inner.runtime.now()) {
                    self.save(&mut read);
                }
                read
            })
        })
    }

    fn save(&self, cache: &mut Cache) {
        let records = &*self.0.records;
        let written = if cache.data.is_empty() {
            records.remove(&cache.key)
        } else {
            records::save(records, &Record(cache.key.clone()), &cache.data)
        };
        if let Err(error) = written {
            log::warn!("could not save what was deleted: {:?}", error.kind);
        }
        // Memory stays what was decided even if storage refused the write.
        cache.raw = records.get(&cache.key);
    }

    /// Whether this very message was deleted or expired, by id only.
    pub fn is_tombstoned(&self, id: &MessageId) -> bool {
        self.load().data.has(id)
    }

    /// Whether an archived message was deleted, by id or by its chat's mark.
    pub fn is_deleted(&self, message: &Message) -> bool {
        self.load().data.is_deleted(message)
    }

    /// `messages` without the deleted ones.
    pub fn keep(&self, mut messages: Vec<Message>) -> Vec<Message> {
        let cache = self.load();
        messages.retain(|m| !cache.data.is_deleted(m));
        messages
    }

    /// Every archived message of the chat sent at or before this is gone.
    pub fn cleared_up_to(&self, chat: &ConversationId) -> Option<Millis> {
        self.load().data.cleared.get(chat.as_str()).copied()
    }

    /// Records messages the user deleted.
    pub fn add_messages(&self, ids: &[MessageId]) {
        let mut cache = self.load();
        let mut fresh = false;
        for id in ids {
            if cache.data.ids.contains(id) {
                continue;
            }
            // One deleted after it expired is the user's now: it moves lists.
            cache.data.expired.shift_remove(id);
            fresh |= cache.data.ids.insert(id.clone());
        }
        if fresh {
            bound(&mut cache.data.ids, MAX_DELETED_MESSAGES);
            self.save(&mut cache);
        }
    }

    /// Records messages that expired.
    pub fn add_expired(&self, ids: &[MessageId]) {
        let mut cache = self.load();
        let mut fresh = false;
        for id in ids {
            if !cache.data.has(id) {
                fresh |= cache.data.expired.insert(id.clone());
            }
        }
        if fresh {
            bound(&mut cache.data.expired, MAX_EXPIRED_MESSAGES);
            self.save(&mut cache);
        }
    }

    /// Records the messages a chat delete removed, given newest first.
    pub fn add_chat_messages(&self, ids: &[MessageId]) {
        let mut cache = self.load();
        let mut fresh = IndexSet::new();
        for id in ids {
            if cache.data.ids.contains(id) || cache.data.chats.contains(id) {
                continue;
            }
            cache.data.expired.shift_remove(id);
            fresh.insert(id.clone());
        }
        if fresh.is_empty() {
            return;
        }
        // Stored oldest first: the newest sit last and are the last to go.
        cache.data.chats.extend(fresh.into_iter().rev());
        bound(&mut cache.data.chats, MAX_CHAT_TOMBSTONES);
        self.save(&mut cache);
    }

    /// Records a chat delete. The mark is a sender's clock, so it is clamped to `at`, when the
    /// delete happened (the server's receive time, else now).
    pub fn clear_up_to(&self, chat: &ConversationId, sent_at: Millis, at: Option<Millis>) {
        if sent_at <= 0 {
            return;
        }
        // The server's time is the true one: a slow clock here must not pull the mark below it.
        let wrote = at
            .filter(|&at| at > 0)
            .unwrap_or_else(|| self.0.runtime.now());
        let mark = sent_at.min(wrote);
        let mut cache = self.load();
        if cache
            .data
            .cleared
            .get(chat.as_str())
            .is_some_and(|&held| held >= mark)
        {
            return;
        }
        cache.data.cleared.insert(chat.as_str().to_owned(), mark);
        cache
            .data
            .cleared_at
            .insert(chat.as_str().to_owned(), wrote);
        self.save(&mut cache);
    }
}
