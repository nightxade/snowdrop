//! Snowdrop's message history: `SQLite`, with every record encrypted by us.
//!
//! Messages are keyed by identity (`author:sentAt`) but *ordered* by `seq`, a local arrival
//! sequence this store assigns: sender clocks can be wrong, arrival order can't. Backfilled
//! history gets seqs below everything stored, so it lands before it.
//!
//! On disk, names (message, chat, contact, attachment, emoji and record keys) appear only blinded,
//! and everything else is sealed to the row it is in. Readable: seq, expiry times, sizes and
//! counts. The sets that would otherwise mark rows (pins, gallery tabs, imported timers not yet
//! started) are sealed entries in a side table.
//!
//! Every write is one transaction. A message row that can't be read is skipped and counted
//! ([`History::skipped`]), never deleted, except by [`History::expired`] once it is past due.
//!
//! [`History`] is synchronous and `Send`: run it on a worker thread.

mod error;
mod originals;
mod place;
mod records;
mod rows;
mod scan;
mod seal;
mod walk;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use snowdrop_domain::gallery::GalleryKind;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::search_text::folded_terms;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId, Seq};
use zeroize::Zeroizing;

pub use error::HistoryError;
pub use originals::{Dropped, Usage};
pub use rows::From;
pub use scan::{Progress, Scan};
pub use snowdrop_crypto::Key32;

use rows::{Ctx, Found, GALLERY_KINDS, PENDING_TIMERS, limit_of, media_label, pinned_label};
use seal::{Blind, Keys};
pub use walk::matches_search;
use walk::{SLICE, Walk};

/// The newest layout this build reads, kept in `user_version`.
const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE messages (
    id BLOB PRIMARY KEY, chat BLOB NOT NULL, seq REAL NOT NULL, expires_at INTEGER,
    body BLOB NOT NULL);
CREATE INDEX messages_chat ON messages (chat, seq, id);
CREATE INDEX messages_seq ON messages (seq, id);
CREATE INDEX messages_expiry ON messages (expires_at, id) WHERE expires_at IS NOT NULL;
CREATE TABLE mentions (
    contact BLOB NOT NULL, message BLOB NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    PRIMARY KEY (contact, message)) WITHOUT ROWID;
CREATE INDEX mentions_message ON mentions (message);
CREATE TABLE side (
    set_key BLOB NOT NULL, entry BLOB NOT NULL, body BLOB NOT NULL,
    PRIMARY KEY (set_key, entry)) WITHOUT ROWID;
CREATE TABLE cursors (chat BLOB PRIMARY KEY, body BLOB NOT NULL);
CREATE TABLE outbox (key BLOB PRIMARY KEY, chat BLOB NOT NULL, body BLOB NOT NULL);
CREATE TABLE originals (key BLOB PRIMARY KEY, chat BLOB NOT NULL, body BLOB NOT NULL);
CREATE INDEX originals_chat ON originals (chat);
CREATE TABLE emoji (key BLOB PRIMARY KEY, body BLOB NOT NULL);
CREATE TABLE records (key BLOB PRIMARY KEY, body BLOB NOT NULL);
CREATE TABLE meta (min_seq REAL NOT NULL, max_seq REAL NOT NULL, key_mark BLOB NOT NULL);
";

/// The result of storing one message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upserted {
    /// As stored (merged, with its seq).
    pub message: Message,
    /// False when the message already existed and was merged.
    pub created: bool,
}

/// Where the new messages of a batch go. Messages already stored keep their seq.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Batch {
    /// Above everything stored.
    Newer,
    /// Below everything stored: older history.
    Older,
    /// History that arrives after linking again: below, except those not older than everything
    /// stored in their chat, which go between the stored ones by send time.
    Placed,
}

/// The result of storing a batch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BatchStored {
    /// As stored, one for each given, in the order given.
    pub messages: Vec<Message>,
    /// Those of them that [`Batch::Placed`] put between or after what was stored.
    pub placed: Vec<Message>,
}

/// What to search. See [`History::search`].
#[derive(Clone, Copy, Default)]
pub struct Search<'a> {
    pub conversation: Option<&'a ConversationId>,
    pub limit: usize,
    /// The name a mention shows (`@name`). Without it a mention is not searchable.
    pub name_for: Option<&'a dyn Fn(&ContactId) -> String>,
}

impl std::fmt::Debug for Search<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Search")
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

/// An outgoing message the backend hasn't acknowledged yet.
#[derive(Clone, PartialEq, Eq)]
pub struct OutboxEntry {
    pub nonce: String,
    pub chat: ConversationId,
    pub created_at: Millis,
    /// The send itself, encoded by whoever queues it.
    pub payload: Vec<u8>,
}

impl std::fmt::Debug for OutboxEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutboxEntry")
            .field("payload_len", &self.payload.len())
            .finish_non_exhaustive()
    }
}

#[derive(Serialize, Deserialize)]
struct OutboxHead {
    nonce: String,
    chat: ConversationId,
    created_at: Millis,
}

/// The full-quality bytes of one of your own sent images, under its attachment id.
#[derive(Clone, PartialEq, Eq)]
pub struct SentMedia {
    pub id: String,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for SentMedia {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SentMedia")
            .field("len", &self.data.len())
            .finish_non_exhaustive()
    }
}

#[derive(Serialize, Deserialize)]
struct Cursor {
    chat: ConversationId,
    seq: Seq,
}

/// A seq worked out from stored ones; only finite ones are ever written.
fn seq_of(value: f64) -> Seq {
    Seq::new(value).unwrap_or_else(|| Seq::from(0))
}

/// The message history.
#[derive(Debug)]
pub struct History {
    db: Connection,
    keys: Keys,
    skipped: u64,
}

impl History {
    /// Opens or creates the history at `path`, readable by this user only.
    pub fn open(path: impl AsRef<Path>, key: &Key32) -> Result<Self, HistoryError> {
        let path = path.as_ref();
        make_private(path)?;
        Self::start(Connection::open(path)?, key)
    }

    /// A history that is gone when dropped, for the demo and tests: the same store, in memory.
    pub fn in_memory() -> Result<Self, HistoryError> {
        Self::start(Connection::open_in_memory()?, &Key32::random())
    }

    fn start(mut db: Connection, key: &Key32) -> Result<Self, HistoryError> {
        let version = |db: &Connection| db.query_row("PRAGMA user_version", [], |row| row.get(0));
        let found: i64 = version(&db)?;
        // Checked before anything is changed: a newer build's file is left as it is.
        if found > SCHEMA_VERSION {
            return Err(HistoryError::NewerSchema { found });
        }
        let keys = Keys::new(key);
        let mark = keys.blind("key", "");
        if found > 0
            && mark
                != db.query_row("SELECT key_mark FROM meta", [], |row| {
                    row.get::<_, Blind>(0)
                })?
        {
            return Err(HistoryError::WrongKey);
        }
        db.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
        db.execute_batch(
            "PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON;
             PRAGMA secure_delete = ON; PRAGMA temp_store = MEMORY;",
        )?;
        db.set_prepared_statement_cache_capacity(32);
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if version(&tx)? == 0 {
            tx.execute_batch(SCHEMA)?;
            tx.execute("INSERT INTO meta VALUES (1, 0, ?1)", [mark])?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        tx.commit()?;
        Ok(Self {
            db,
            keys,
            skipped: 0,
        })
    }

    /// Whether no message was ever stored, or all of them were cleared.
    pub fn is_empty(&self) -> Result<bool, HistoryError> {
        let sql = "SELECT NOT EXISTS (SELECT 1 FROM messages)";
        Ok(self.db.query_row(sql, [], |row| row.get(0))?)
    }

    /// How many unreadable rows have been passed over since opening (a row met twice counts twice).
    pub fn skipped(&self) -> u64 {
        self.skipped
    }

    fn read<T>(
        &mut self,
        f: impl FnOnce(&mut Ctx<'_>) -> Result<T, HistoryError>,
    ) -> Result<T, HistoryError> {
        f(&mut Ctx {
            db: &self.db,
            keys: &self.keys,
            skipped: &mut self.skipped,
        })
    }

    /// Runs `f` as one transaction.
    fn write<T>(
        &mut self,
        f: impl FnOnce(&mut Ctx<'_>) -> Result<T, HistoryError>,
    ) -> Result<T, HistoryError> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let out = f(&mut Ctx {
            db: &tx,
            keys: &self.keys,
            skipped: &mut self.skipped,
        })?;
        tx.commit()?;
        Ok(out)
    }

    pub fn get(&mut self, id: &MessageId) -> Result<Option<Message>, HistoryError> {
        self.read(|ctx| Ok(ctx.find(id)?.message))
    }

    /// Inserts a message, or merges it into the stored copy. A new one gets the next seq unless it
    /// already carries one (optimistic sends reserve theirs).
    pub fn upsert(
        &mut self,
        message: Message,
        merge: impl Fn(Message, Message) -> Message,
    ) -> Result<Upserted, HistoryError> {
        self.write(|ctx| upsert(ctx, message, &merge))
    }

    /// Stores a batch in timeline order; see [`Batch`].
    pub fn upsert_many(
        &mut self,
        messages: Vec<Message>,
        batch: Batch,
        merge: impl Fn(Message, Message) -> Message,
    ) -> Result<BatchStored, HistoryError> {
        self.write(|ctx| upsert_many(ctx, messages, batch, &merge))
    }

    /// Stores messages from another history, each at the seq it has there.
    pub fn store_as_they_are(&mut self, messages: Vec<Message>) -> Result<(), HistoryError> {
        self.write(|ctx| {
            for message in messages {
                upsert(ctx, message, &|_, copy| copy)?;
            }
            Ok(())
        })
    }

    /// Changes a stored message; `None` if there is none. Its id and place never change.
    pub fn update(
        &mut self,
        id: &MessageId,
        change: impl FnOnce(Message) -> Message,
    ) -> Result<Option<Message>, HistoryError> {
        self.write(|ctx| {
            let found = ctx.find(id)?;
            let Some(before) = found.message.clone() else {
                return Ok(None);
            };
            let (id, seq) = (before.id.clone(), before.seq);
            let mut next = change(before);
            next.id = id;
            next.seq = seq.or(next.seq);
            ctx.store(&found, &next)?;
            Ok(Some(next))
        })
    }

    pub fn delete(&mut self, id: &MessageId) -> Result<(), HistoryError> {
        self.write(|ctx| ctx.remove(id))
    }

    /// Reserves a seq for a message that will be stored later.
    pub fn allocate_seq(&mut self) -> Result<Seq, HistoryError> {
        self.write(|ctx| {
            let next = ctx.highest_and_lowest()?.0 + 1.0;
            ctx.note_seq(next)?;
            Ok(seq_of(next))
        })
    }

    /// Up to `limit` messages of a chat, in ascending seq order.
    pub fn page(
        &mut self,
        chat: &ConversationId,
        from: From,
        limit: usize,
    ) -> Result<Vec<Message>, HistoryError> {
        self.read(|ctx| ctx.page(chat, from, limit))
    }

    /// Every message of a chat above `after`, ascending.
    pub fn list_after(
        &mut self,
        chat: &ConversationId,
        after: Seq,
    ) -> Result<Vec<Message>, HistoryError> {
        self.page(chat, From::After(after), usize::MAX)
    }

    pub fn latest(&mut self, chat: &ConversationId) -> Result<Option<Message>, HistoryError> {
        Ok(self.page(chat, From::Newest, 1)?.pop())
    }

    /// The newest message that is not a system line.
    pub fn latest_real(&mut self, chat: &ConversationId) -> Result<Option<Message>, HistoryError> {
        self.newest_where(chat, |m| m.kind == MessageKind::Normal)
    }

    /// The newest message that may stand as the chat's preview.
    pub fn latest_preview(
        &mut self,
        chat: &ConversationId,
    ) -> Result<Option<Message>, HistoryError> {
        self.newest_where(chat, |m| !m.previewless)
    }

    fn newest_where(
        &mut self,
        chat: &ConversationId,
        wanted: impl Fn(&Message) -> bool,
    ) -> Result<Option<Message>, HistoryError> {
        let mut from = From::Newest;
        loop {
            let page = self.page(chat, from, 50)?;
            let next = page.first().and_then(|m| m.seq);
            if let Some(found) = page.into_iter().rev().find(&wanted) {
                return Ok(Some(found));
            }
            match next {
                Some(seq) => from = From::Before(seq),
                None => return Ok(None),
            }
        }
    }

    /// How many messages a chat holds, readable or not.
    pub fn count(&mut self, chat: &ConversationId) -> Result<u64, HistoryError> {
        self.read(|ctx| {
            Ok(ctx.db.query_row(
                "SELECT count(*) FROM messages WHERE chat = ?1",
                [ctx.chat_key(chat)],
                |row| row.get(0),
            )?)
        })
    }

    /// Messages whose displayed text has every word of `text`, ignoring case, diacritics and
    /// Unicode normal forms. Within a chat: newest first by arrival, stopping at the limit. Across
    /// chats: the `limit` most recently sent of the whole history, newest first.
    pub fn search(
        &mut self,
        text: &str,
        search: Search<'_>,
        scan: &mut Scan<'_>,
    ) -> Result<Vec<Message>, HistoryError> {
        let terms = folded_terms(text);
        if terms.is_empty() || search.limit == 0 {
            return Ok(Vec::new());
        }
        self.read(|ctx| {
            let scoped = search.conversation.is_some();
            let mut walk = Walk::new(search.conversation.map(|c| ctx.chat_key(c)));
            let mut found: Vec<Message> = Vec::new();
            loop {
                scan.check()?;
                let rows = walk.next(ctx)?;
                let mut changed = false;
                for row in &rows {
                    let Some(message) = ctx.decode(row) else {
                        continue;
                    };
                    if matches_search(&message, &terms, search.name_for)
                        && (!scoped || found.len() < search.limit)
                    {
                        found.push(message);
                        changed = true;
                    }
                }
                // Arrival is not send order, so across chats a later slice can hold newer ones.
                if !scoped && changed {
                    found.sort_by(|a, b| b.sent_at.cmp(&a.sent_at).then(b.seq.cmp(&a.seq)));
                    found.truncate(search.limit);
                }
                if rows.len() < SLICE || (scoped && found.len() >= search.limit) {
                    return Ok(found);
                }
                if changed {
                    scan.report(Progress::Matches(&found));
                }
            }
        })
    }

    /// A chat's gallery tab: the messages with something for it, newest first. Page on by passing
    /// the last one's seq as `before`.
    pub fn media(
        &mut self,
        chat: &ConversationId,
        kind: GalleryKind,
        before: Option<Seq>,
        limit: usize,
        scan: &mut Scan<'_>,
    ) -> Result<Vec<Message>, HistoryError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        scan.check()?;
        let label = media_label(kind, chat);
        self.write(|ctx| ctx.side_messages(&label, true, before, limit, &|| scan.check()))
    }

    /// Messages mentioning a contact, newest first.
    pub fn mentions(
        &mut self,
        contact: &ContactId,
        before: Option<Seq>,
        limit: usize,
    ) -> Result<Vec<Message>, HistoryError> {
        self.read(|ctx| {
            let key = ctx.keys.blind("contact", contact.as_str());
            let bound = before.map_or(f64::INFINITY, Seq::get);
            let rows = ctx.rows(
                "SELECT m.id, m.chat, m.seq, m.body FROM mentions
                 JOIN messages m ON m.id = mentions.message
                 WHERE mentions.contact = ?1 AND m.seq < ?2 ORDER BY m.seq DESC, m.id DESC",
                params![key, bound],
            )?;
            Ok(rows
                .iter()
                .filter_map(|row| ctx.decode(row))
                .filter(|m| !m.deleted && m.ranges.iter().any(|r| r.mention() == Some(contact)))
                .take(limit)
                .collect())
        })
    }

    /// Pinned messages of a chat, newest first.
    pub fn pinned(
        &mut self,
        chat: &ConversationId,
        limit: usize,
    ) -> Result<Vec<Message>, HistoryError> {
        let label = pinned_label(chat);
        self.write(|ctx| ctx.side_messages(&label, true, None, limit, &|| Ok(())))
    }

    /// Imported timers whose deadline still has to be settled, oldest first.
    pub fn pending_history_timers(&mut self) -> Result<Vec<Message>, HistoryError> {
        self.write(|ctx| ctx.side_messages(PENDING_TIMERS, false, None, usize::MAX, &|| Ok(())))
    }

    /// Which of these attachment ids a stored message still shows.
    pub fn attachments_in_use(
        &mut self,
        ids: &BTreeSet<String>,
        scan: &mut Scan<'_>,
    ) -> Result<BTreeSet<String>, HistoryError> {
        self.read(|ctx| ctx.attachments_in_use(ids, scan))
    }

    /// Up to `limit` messages whose time is up, soonest first. Past-due rows that can't be read are
    /// deleted here: nothing else would ever remove them.
    pub fn expired(&mut self, now: Millis, limit: usize) -> Result<Vec<Message>, HistoryError> {
        self.write(|ctx| {
            let mut out = Vec::new();
            let mut unreadable: Vec<Blind> = Vec::new();
            let mut after: (Millis, Vec<u8>) = (Millis::MIN, Vec::new());
            while out.len() < limit {
                let mut statement = ctx.db.prepare_cached(
                    "SELECT id, chat, seq, body, expires_at FROM messages
                     WHERE expires_at <= ?1 AND (expires_at, id) > (?2, ?3)
                     ORDER BY expires_at, id LIMIT ?4",
                )?;
                let page = statement
                    .query_map(params![now, after.0, after.1, limit_of(limit)], |row| {
                        Ok((rows::Raw::read(row)?, row.get::<_, Millis>(4)?))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                drop(statement);
                let Some((last, at)) = page.last() else {
                    break;
                };
                after = (*at, last.id.to_vec());
                for (raw, _) in &page {
                    match ctx.decode(raw) {
                        Some(message) if out.len() < limit => out.push(message),
                        Some(_) => {}
                        None => unreadable.push(raw.id),
                    }
                }
            }
            for id in unreadable {
                ctx.db.execute("DELETE FROM messages WHERE id = ?1", [id])?;
            }
            Ok(out)
        })
    }

    /// The earliest expiry of any stored message, readable or not.
    pub fn next_expiry(&mut self) -> Result<Option<Millis>, HistoryError> {
        self.read(|ctx| {
            Ok(ctx.db.query_row(
                "SELECT min(expires_at) FROM messages WHERE expires_at IS NOT NULL",
                [],
                |row| row.get(0),
            )?)
        })
    }

    /// Per chat, the seq of the last read message.
    pub fn read_cursors(&mut self) -> Result<BTreeMap<ConversationId, Seq>, HistoryError> {
        self.read(|ctx| {
            let mut out = BTreeMap::new();
            let mut statement = ctx.db.prepare_cached("SELECT chat, body FROM cursors")?;
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<Vec<(Blind, Vec<u8>)>>>()?;
            for (key, body) in rows {
                match ctx.keys.open_json::<Cursor>("cursors", &[&key], &body) {
                    Some(cursor) => {
                        out.insert(cursor.chat, cursor.seq);
                    }
                    None => ctx.skip(),
                }
            }
            Ok(out)
        })
    }

    pub fn set_read_cursor(&mut self, chat: &ConversationId, seq: Seq) -> Result<(), HistoryError> {
        self.write(|ctx| {
            let key = ctx.chat_key(chat);
            let cursor = Cursor {
                chat: chat.clone(),
                seq,
            };
            let body = ctx.keys.seal_json("cursors", &[&key], &cursor)?;
            ctx.db.execute(
                "INSERT OR REPLACE INTO cursors (chat, body) VALUES (?1, ?2)",
                params![key, body],
            )?;
            Ok(())
        })
    }

    /// Stores an outgoing message's pending row and its outbox entry together.
    pub fn stage_outgoing(
        &mut self,
        pending: &Message,
        entry: &OutboxEntry,
    ) -> Result<(), HistoryError> {
        self.write(|ctx| {
            let found = ctx.find(&pending.id)?;
            ctx.store(&found, pending)?;
            put_outbox(ctx, entry)
        })
    }

    /// Replaces a pending row with the acknowledged message, merged with anything already stored
    /// under its real id, and keeps the given originals. An original the database refuses (a full
    /// disk) never undoes recording a message that was sent: its attachment loses the flag instead.
    pub fn commit_outgoing(
        &mut self,
        nonce: &str,
        sent: &Message,
        merge: impl Fn(Message, Message) -> Message,
        media: &[SentMedia],
    ) -> Result<Upserted, HistoryError> {
        let mut refused: BTreeSet<&str> = BTreeSet::new();
        loop {
            let mut failing = None;
            let result = self.write(|ctx| {
                let stored = commit_row(ctx, nonce, sent.clone(), &merge, &refused)?;
                if !stored.message.deleted {
                    for item in media {
                        if !refused.contains(item.id.as_str()) {
                            ctx.save_media(&stored.message.conversation_id, item)
                                .inspect_err(|_| failing = Some(item.id.as_str()))?;
                        }
                    }
                }
                Ok(stored)
            });
            match (result, failing) {
                (Ok(stored), _) => return Ok(stored),
                (Err(_), Some(id)) => {
                    refused.insert(id);
                }
                // The transaction itself failed: once more without any copy.
                (Err(_), None) if media.iter().any(|m| !refused.contains(m.id.as_str())) => {
                    refused.extend(media.iter().map(|m| m.id.as_str()));
                }
                (Err(error), None) => return Err(error),
            }
        }
    }

    /// Drops an unsent message's pending row and outbox entry.
    pub fn discard_outgoing(&mut self, nonce: &str) -> Result<(), HistoryError> {
        self.write(|ctx| {
            ctx.remove(&MessageId::pending(nonce))?;
            delete_outbox(ctx, nonce)
        })
    }

    pub fn put_outbox(&mut self, entry: &OutboxEntry) -> Result<(), HistoryError> {
        self.write(|ctx| put_outbox(ctx, entry))
    }

    pub fn delete_outbox(&mut self, nonce: &str) -> Result<(), HistoryError> {
        self.write(|ctx| delete_outbox(ctx, nonce))
    }

    /// The queued sends, oldest first.
    pub fn list_outbox(&mut self) -> Result<Vec<OutboxEntry>, HistoryError> {
        self.read(|ctx| {
            let mut statement = ctx
                .db
                .prepare_cached("SELECT key, chat, body FROM outbox")?;
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<rusqlite::Result<Vec<(Blind, Blind, Vec<u8>)>>>()?;
            let mut out = Vec::with_capacity(rows.len());
            for (key, chat, body) in rows {
                let entry = ctx
                    .keys
                    .open("outbox", &[&key, &chat], &body)
                    .and_then(|plain| decode_outbox(&plain));
                match entry {
                    Some(entry) => out.push(entry),
                    None => ctx.skip(),
                }
            }
            out.sort_by(|a, b| (a.created_at, &a.nonce).cmp(&(b.created_at, &b.nonce)));
            Ok(out)
        })
    }

    /// Keeps the original of a photo in this chat, see [`History::commit_outgoing`].
    pub fn put_original(
        &mut self,
        chat: &ConversationId,
        original: &SentMedia,
    ) -> Result<(), HistoryError> {
        self.write(|ctx| ctx.save_media(chat, original))
    }

    /// A kept original, if there is one.
    pub fn read_sent_media(&mut self, id: &str) -> Result<Option<Vec<u8>>, HistoryError> {
        self.read(|ctx| ctx.read_media(id))
    }

    /// The space kept originals take: all of them, or those of messages sent before `older_than`.
    pub fn sent_originals_usage(
        &mut self,
        older_than: Option<Millis>,
        scan: &mut Scan<'_>,
    ) -> Result<Usage, HistoryError> {
        self.read(|ctx| ctx.usage(older_than, scan))
    }

    /// Removes the kept originals of photos sent before `older_than` ([`Millis::MAX`]: all of them)
    /// and clears their flags, one transaction per message. Abandoning it keeps what was done.
    pub fn drop_sent_originals(
        &mut self,
        older_than: Millis,
        scan: &mut Scan<'_>,
    ) -> Result<Dropped, HistoryError> {
        let ids = self.read(|ctx| ctx.originals_candidates(older_than, scan))?;
        let mut dropped = Dropped::default();
        for id in ids {
            scan.check()?;
            self.write(|ctx| ctx.drop_originals(&id, older_than, &mut dropped))?;
        }
        Ok(dropped)
    }

    /// Keeps the image of a custom emoji under its content key, once. Only
    /// [`History::clear_messages`] removes it.
    pub fn put_emoji_image(&mut self, key: &str, image: &[u8]) -> Result<(), HistoryError> {
        self.write(|ctx| {
            if read_emoji(ctx, key)?.is_some() {
                return Ok(());
            }
            let id = ctx.keys.blind("emoji", key);
            let body = ctx.keys.seal("emoji", &[&id], image);
            ctx.db.execute(
                "INSERT OR REPLACE INTO emoji (key, body) VALUES (?1, ?2)",
                params![id, body],
            )?;
            Ok(())
        })
    }

    pub fn read_emoji_image(&mut self, key: &str) -> Result<Option<Vec<u8>>, HistoryError> {
        self.read(|ctx| read_emoji(ctx, key))
    }

    /// Removes everything of one chat: messages, read position, kept originals and queued sends.
    pub fn delete_conversation(&mut self, chat: &ConversationId) -> Result<(), HistoryError> {
        self.write(|ctx| {
            let key = ctx.chat_key(chat);
            ctx.forget_timers(&key)?;
            let own = GALLERY_KINDS
                .map(|kind| media_label(kind, chat))
                .into_iter()
                .chain([pinned_label(chat)]);
            for label in own {
                ctx.db.execute(
                    "DELETE FROM side WHERE set_key = ?1",
                    [ctx.keys.blind("set", &label)],
                )?;
            }
            for table in ["messages", "cursors", "outbox", "originals"] {
                ctx.db
                    .execute(&format!("DELETE FROM {table} WHERE chat = ?1"), [key])?;
            }
            Ok(())
        })?;
        self.empty_log()
    }

    /// Wipes all history. The app's records stay.
    pub fn clear_messages(&mut self) -> Result<(), HistoryError> {
        self.write(|ctx| {
            ctx.db.execute_batch(
                "DELETE FROM messages; DELETE FROM side; DELETE FROM cursors; DELETE FROM outbox;
                 DELETE FROM originals; DELETE FROM emoji; UPDATE meta SET min_seq = 1, max_seq = 0;",
            )?;
            Ok(())
        })?;
        self.empty_log()
    }

    /// The write-ahead log still holds what a wipe took out of the database, until it is written
    /// back and cut to nothing.
    fn empty_log(&self) -> Result<(), HistoryError> {
        self.db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }
}

/// Creates the file, or narrows an existing one, to its owner. `SQLite` gives `-wal` and `-shm` the
/// database file's mode; ones left from before are narrowed too.
#[cfg(unix)]
fn make_private(path: &Path) -> Result<(), HistoryError> {
    use std::fs::{OpenOptions, Permissions, set_permissions};
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)?;
    set_permissions(path, Permissions::from_mode(0o600))?;
    for suffix in ["-wal", "-shm"] {
        let mut side = path.as_os_str().to_owned();
        side.push(suffix);
        match set_permissions(&side, Permissions::from_mode(0o600)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn make_private(_path: &Path) -> Result<(), HistoryError> {
    Ok(())
}

fn upsert(
    ctx: &mut Ctx<'_>,
    message: Message,
    merge: &impl Fn(Message, Message) -> Message,
) -> Result<Upserted, HistoryError> {
    let found = ctx.find(&message.id)?;
    let (message, created) = match found.message.clone() {
        Some(existing) => (merge(existing, message), false),
        None => (with_seq(ctx, message)?, true),
    };
    ctx.store(&found, &message)?;
    Ok(Upserted { message, created })
}

fn with_seq(ctx: &Ctx<'_>, mut message: Message) -> Result<Message, HistoryError> {
    if message.seq.is_none() {
        message.seq = Some(seq_of(ctx.highest_and_lowest()?.0 + 1.0));
    }
    Ok(message)
}

fn upsert_many(
    ctx: &mut Ctx<'_>,
    messages: Vec<Message>,
    batch: Batch,
    merge: &impl Fn(Message, Message) -> Message,
) -> Result<BatchStored, HistoryError> {
    // The new ids in the order first seen, each with its last copy.
    let mut unseen: Vec<&Message> = Vec::new();
    let mut places: HashMap<&MessageId, Option<usize>> = HashMap::new();
    for message in &messages {
        match places.get(&message.id) {
            Some(Some(at)) => unseen[*at] = message,
            Some(None) => {}
            None => {
                let new = ctx.find(&message.id)?.message.is_none();
                places.insert(&message.id, new.then_some(unseen.len()));
                if new {
                    unseen.push(message);
                }
            }
        }
    }
    let (highest, lowest) = ctx.highest_and_lowest()?;
    let plan = if batch == Batch::Placed {
        place::plan(ctx, &unseen, highest)?
    } else {
        HashMap::new()
    };
    let fresh = unseen.len() - plan.len();
    let mut next = if batch == Batch::Newer {
        highest + 1.0
    } else {
        lowest - f64::from(u32::try_from(fresh).unwrap_or(u32::MAX))
    };
    let mut out = BatchStored::default();
    for message in messages {
        let found: Found = ctx.find(&message.id)?;
        let stored = if let Some(existing) = found.message.clone() {
            merge(existing, message)
        } else {
            let mut message = message;
            if message.seq.is_none() {
                let planned = plan.get(&message.id).copied();
                message.seq = Some(seq_of(planned.unwrap_or_else(|| {
                    next += 1.0;
                    next - 1.0
                })));
            }
            message
        };
        ctx.store(&found, &stored)?;
        if plan.contains_key(&stored.id) {
            out.placed.push(stored.clone());
        }
        out.messages.push(stored);
    }
    Ok(out)
}

/// The message half of a commit: the pending row and outbox entry go, the sent one is stored.
fn commit_row(
    ctx: &mut Ctx<'_>,
    nonce: &str,
    sent: Message,
    merge: &impl Fn(Message, Message) -> Message,
    refused: &BTreeSet<&str>,
) -> Result<Upserted, HistoryError> {
    ctx.remove(&MessageId::pending(nonce))?;
    delete_outbox(ctx, nonce)?;
    let found = ctx.find(&sent.id)?;
    let (mut message, created) = match found.message.clone() {
        Some(existing) => (merge(existing, sent), false),
        None => (with_seq(ctx, sent)?, true),
    };
    // Deleted for everyone: there is nothing to keep a copy of.
    let deleted = message.deleted;
    for attachment in &mut message.attachments {
        if deleted || refused.contains(attachment.id.as_str()) {
            attachment.original = false;
        }
    }
    ctx.store(&found, &message)?;
    Ok(Upserted { message, created })
}

fn put_outbox(ctx: &mut Ctx<'_>, entry: &OutboxEntry) -> Result<(), HistoryError> {
    let key = ctx.keys.blind("outbox", &entry.nonce);
    let chat = ctx.chat_key(&entry.chat);
    let head = serde_json::to_vec(&OutboxHead {
        nonce: entry.nonce.clone(),
        chat: entry.chat.clone(),
        created_at: entry.created_at,
    })
    .map_err(|_| HistoryError::Encode)?;
    // Head length, head, payload: the payload's bytes are not worth spelling out as JSON.
    let length = u32::try_from(head.len()).map_err(|_| HistoryError::Encode)?;
    let plain = Zeroizing::new([&length.to_le_bytes(), &head[..], &entry.payload].concat());
    let body = ctx.keys.seal("outbox", &[&key, &chat], &plain);
    ctx.db.execute(
        "INSERT OR REPLACE INTO outbox (key, chat, body) VALUES (?1, ?2, ?3)",
        params![key, chat, body],
    )?;
    Ok(())
}

fn decode_outbox(plain: &[u8]) -> Option<OutboxEntry> {
    let (length, rest) = plain.split_first_chunk()?;
    let (head, payload) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
    let head: OutboxHead = serde_json::from_slice(head).ok()?;
    Some(OutboxEntry {
        nonce: head.nonce,
        chat: head.chat,
        created_at: head.created_at,
        payload: payload.to_vec(),
    })
}

fn delete_outbox(ctx: &mut Ctx<'_>, nonce: &str) -> Result<(), HistoryError> {
    let key = ctx.keys.blind("outbox", nonce);
    ctx.db.execute("DELETE FROM outbox WHERE key = ?1", [key])?;
    Ok(())
}

fn read_emoji(ctx: &mut Ctx<'_>, key: &str) -> Result<Option<Vec<u8>>, HistoryError> {
    let id = ctx.keys.blind("emoji", key);
    let body = ctx
        .db
        .query_row("SELECT body FROM emoji WHERE key = ?1", [id], |row| {
            row.get::<_, Vec<u8>>(0)
        })
        .optional()?;
    let Some(body) = body else {
        return Ok(None);
    };
    let image = ctx.keys.open("emoji", &[&id], &body);
    if image.is_none() {
        ctx.skip();
    }
    Ok(image.map(|i| i.to_vec()))
}
