//! Takes over what the web app kept: its records (settings, spaces, drafts) and its history.
//!
//! Both are in files of the web engine, in the folder of the web app: `localStorage` and
//! `IndexedDB`, each a `SQLite` database. Every value in them is sealed by the web app
//! (`src/core/persistence`), under a key the shell gives to both apps.
//!
//! The files are only read. The web app must not be running meanwhile. What can't be read is
//! counted and left out; a layout that is not the known one is refused as a whole.

mod seal;
mod value;
mod waiting;
mod webkit;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use snowdrop_crypto::Key32;
use snowdrop_domain::{ConversationId, Message, Seq};
use snowdrop_history::{History, HistoryError, SentMedia};
use zeroize::Zeroizing;

use seal::Seal;
use value::Value;
use webkit::{Database, LocalStorage};

/// The web app's database, and the layout of it that is understood.
const DATABASE: &str = "snowdrop-signal-cli";
const VERSION: u64 = 8;
/// How many messages are stored at once.
const BATCH: usize = 500;

#[derive(Debug, thiserror::Error)]
pub enum MovingError {
    #[error("the old app's storage can't be read")]
    Database(#[from] rusqlite::Error),
    #[error("the old app's storage has another layout (version {0})")]
    Layout(String),
    #[error("the history can't be written")]
    History(#[from] HistoryError),
}

/// What was taken over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    pub messages: u64,
    /// The full-size copies of photos the user sent.
    pub originals: u64,
    /// Messages that waited to be sent. They come back as not sent, for the user to try again.
    pub waiting: u64,
    /// What could not be read, and stays behind.
    pub unreadable: u64,
}

/// The storage of the web app.
pub struct Old {
    records: Option<LocalStorage>,
    history: Option<Database>,
    seal: Seal,
}

impl std::fmt::Debug for Old {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Old").finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cursor {
    conversation_id: ConversationId,
    seq: Seq,
}

/// Where a kept original belongs.
struct Original {
    id: String,
    chat: ConversationId,
}

impl Old {
    /// `folder` is the data folder of the web app, `key` the one the shell gives its page. Without
    /// any storage in there it is empty.
    pub fn open(folder: &Path, key: &Key32) -> Result<Self, MovingError> {
        let history = webkit::find_database(folder, DATABASE)?;
        if let Some(history) = &history
            && history.version != VERSION.to_string()
        {
            return Err(MovingError::Layout(history.version.clone()));
        }
        Ok(Self {
            records: LocalStorage::open(folder)?,
            history,
            seal: Seal::new(key),
        })
    }

    /// Whether there are files of it. It takes no key to look.
    pub fn is_there(folder: &Path) -> bool {
        webkit::is_there(folder)
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_none() && self.history.is_none()
    }

    /// The records under their names. One that can't be read is left out, as the web app does.
    pub fn records(&self) -> Result<BTreeMap<String, String>, MovingError> {
        let all = self.records.as_ref().map(LocalStorage::all);
        let all = all.transpose()?.unwrap_or_default();
        Ok(self.seal.records(all))
    }

    /// Copies the history. `into` is to be empty. `progress` hears how many of how many messages
    /// are done.
    pub fn copy_history(
        &self,
        into: &mut History,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<Moved, MovingError> {
        let mut moved = Moved::default();
        let Some(old) = &self.history else {
            return Ok(moved);
        };
        let total = old.count("messages")?;
        let mut done = 0;
        let mut originals = HashMap::new();
        let mut emoji = HashMap::new();
        old.each("messages", BATCH, |rows| {
            let mut messages = Vec::with_capacity(rows.len());
            done += rows.len() as u64;
            for row in rows {
                let message = row.and_then(|row| self.json::<Message>(&row));
                let Some(message) = message else {
                    moved.unreadable += 1;
                    continue;
                };
                self.note_files(&message, &mut originals, &mut emoji);
                messages.push(message);
            }
            moved.messages += messages.len() as u64;
            into.store_as_they_are(messages)?;
            progress(done, total);
            Ok(())
        })?;
        old.each("readCursors", BATCH, |rows| {
            for row in rows {
                match row.and_then(|row| self.json::<Cursor>(&row)) {
                    Some(cursor) => into.set_read_cursor(&cursor.conversation_id, cursor.seq)?,
                    None => moved.unreadable += 1,
                }
            }
            Ok(())
        })?;
        // One at a time: each can be many megabytes.
        old.each("sentMedia", 1, |rows| {
            for row in rows {
                let opened = row.and_then(|row| {
                    let original = originals.get(row.text("id")?)?;
                    Some((original, self.open_payload(&row)?))
                });
                let Some((Original { id, chat }, data)) = opened else {
                    moved.unreadable += 1;
                    continue;
                };
                let media = SentMedia {
                    id: id.clone(),
                    data: data.to_vec(),
                };
                into.put_original(chat, &media)?;
                moved.originals += 1;
            }
            Ok(())
        })?;
        old.each("emojiImages", BATCH, |rows| {
            for row in rows {
                let opened = row.and_then(|row| {
                    let key: &String = emoji.get(row.text("id")?)?;
                    Some((key, self.open_payload(&row)?))
                });
                match opened {
                    Some((key, image)) => into.put_emoji_image(key, &image)?,
                    None => moved.unreadable += 1,
                }
            }
            Ok(())
        })?;
        let mut files = HashMap::new();
        old.each("outboxAttachments", 1, |rows| {
            for row in rows.into_iter().flatten() {
                // One that is missing below is counted there, with its message.
                if let (Some(id), Some(data)) = (row.text("id"), self.open_payload(&row)) {
                    files.insert(id.to_owned(), data);
                }
            }
            Ok(())
        })?;
        old.each("outbox", BATCH, |rows| {
            for row in rows {
                let entry = row.and_then(|row| {
                    let plain = self.seal.open(row.bytes("payload")?, row.text("nonce")?)?;
                    waiting::entry(&row, &plain, &mut files)
                });
                let Some(entry) = entry else {
                    moved.unreadable += 1;
                    continue;
                };
                into.put_outbox(&entry)?;
                moved.waiting += 1;
            }
            Ok(())
        })?;
        Ok(moved)
    }

    /// The files of a message are stored under names that say nothing: this is what they will be.
    fn note_files(
        &self,
        message: &Message,
        originals: &mut HashMap<String, Original>,
        emoji: &mut HashMap<String, String>,
    ) {
        for attachment in message.attachments.iter().filter(|a| a.original) {
            let original = Original {
                id: attachment.id.clone(),
                chat: message.conversation_id.clone(),
            };
            originals.insert(self.seal.blind(&attachment.id), original);
        }
        for used in message.sent_emoji.iter().flatten() {
            let stored = self.seal.blind(&format!("emoji:{}", used.image));
            emoji.insert(stored, used.image.clone());
        }
    }

    /// What is sealed in a row, bound to its id.
    fn open_payload(&self, row: &Value) -> Option<Zeroizing<Vec<u8>>> {
        self.seal.open(row.bytes("payload")?, row.text("id")?)
    }

    fn json<T: DeserializeOwned>(&self, row: &Value) -> Option<T> {
        serde_json::from_slice(&self.open_payload(row)?).ok()
    }
}
