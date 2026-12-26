//! The chats and contacts as last shown, so that a start with a refused account can still show
//! them: the backend can list nothing then, and the history holds no names. Photo links are left
//! out (they end with the session). Verification marks are never in these records, so nothing
//! here can show somebody as verified.

use std::fmt;
use std::rc::Rc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::text::utf16_len;

use super::Stores;
use crate::records::Records;

/// The record is `{SNAPSHOT_KEY_PREFIX}:{scope}`.
pub const SNAPSHOT_KEY_PREFIX: &str = "snowdrop.accountSnapshot";

/// Beyond this nothing is saved: settings and drafts share the storage quota. In UTF-16 units,
/// which the quota counts.
pub const MAX_SNAPSHOT_CHARS: usize = 1_000_000;

#[derive(Serialize)]
struct Snapshot {
    #[serde(rename = "self")]
    me: Contact,
    contacts: Vec<Contact>,
    conversations: Vec<Conversation>,
}

fn without_photo(contact: &Contact) -> Contact {
    Contact {
        avatar_url: None,
        ..contact.clone()
    }
}

/// The entries that can be read.
fn entries<T: DeserializeOwned>(list: &[Value]) -> Vec<T> {
    list.iter()
        .filter_map(|entry| T::deserialize(entry).ok())
        .collect()
}

#[derive(Clone)]
pub struct AccountSnapshot {
    stores: Stores,
    records: Rc<dyn Records>,
    scope: Rc<dyn Fn() -> String>,
}

impl fmt::Debug for AccountSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountSnapshot").finish_non_exhaustive()
    }
}

impl AccountSnapshot {
    pub fn new(
        stores: &Stores,
        records: Rc<dyn Records>,
        scope: impl Fn() -> String + 'static,
    ) -> Self {
        Self {
            stores: stores.clone(),
            records,
            scope: Rc::new(scope),
        }
    }

    fn key(&self) -> String {
        format!("{SNAPSHOT_KEY_PREFIX}:{}", (self.scope)())
    }

    /// What is shown now, if a completed sync has filled it.
    fn current(&self) -> Option<Snapshot> {
        let session = self.stores.session.get();
        if !session.phase().is_synced() {
            return None;
        }
        let me = without_photo(session.me.as_ref()?);
        let contacts = self.stores.contacts.get();
        let conversations = self.stores.conversations.get();
        Some(Snapshot {
            me,
            contacts: contacts.all().map(|c| without_photo(c)).collect(),
            conversations: conversations
                .all()
                .map(|c| Conversation {
                    avatar_url: None,
                    ..Conversation::clone(c)
                })
                .collect(),
        })
    }

    pub fn save(&self) {
        let Some(snapshot) = self.current() else {
            return;
        };
        let Ok(record) = serde_json::to_string(&snapshot) else {
            return;
        };
        if utf16_len(&record) > MAX_SNAPSHOT_CHARS {
            return;
        }
        if let Err(error) = self.records.set(&self.key(), &record) {
            // The last saved chats stay.
            log::debug!("could not save the chat list: {:?}", error.kind);
        }
    }

    /// Fills the stores from what was saved; false if there is nothing usable.
    pub fn restore(&self) -> bool {
        let Some(saved) = self
            .records
            .get(&self.key())
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        else {
            return false;
        };
        let list = |key| saved.get(key).and_then(Value::as_array);
        let me = saved
            .get("self")
            .and_then(|me| Contact::deserialize(me).ok());
        let (Some(me), Some(contacts), Some(conversations)) =
            (me, list("contacts"), list("conversations"))
        else {
            return false;
        };
        self.stores.session.update(|s| s.me = Some(me));
        self.stores
            .contacts
            .update(|c| c.upsert_many(entries(contacts)));
        self.stores
            .conversations
            .update(|c| c.upsert_many(entries(conversations)));
        true
    }
}
