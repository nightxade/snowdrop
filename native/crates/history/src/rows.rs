//! Rows in and out. Everything here runs inside one operation (`Ctx`), so a write's message row,
//! mentions, side entries and kept originals commit or vanish together.

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use snowdrop_domain::body_limit::cap_message;
use snowdrop_domain::gallery::{GalleryKind, has_gallery_items};
use snowdrop_domain::mentions::mentions_of;
use snowdrop_domain::{ConversationId, Message, MessageId, Seq};

use crate::HistoryError;
use crate::seal::{Blind, Keys};
use crate::walk::{SLICE, Walk};

/// Where a page of a chat starts. Seq bounds are exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// The newest messages.
    Newest,
    /// The newest ones below this.
    Before(Seq),
    /// The oldest messages.
    Oldest,
    /// The oldest ones above this.
    After(Seq),
}

pub(crate) const PENDING_TIMERS: &str = "pending-timers";

pub(crate) fn pinned_label(chat: &ConversationId) -> String {
    format!("pinned:{chat}")
}

pub(crate) fn media_label(kind: GalleryKind, chat: &ConversationId) -> String {
    format!("media:{kind:?}:{chat}")
}

pub(crate) const GALLERY_KINDS: [GalleryKind; 4] = [
    GalleryKind::Media,
    GalleryKind::Audio,
    GalleryKind::Files,
    GalleryKind::Links,
];

/// Every side set a message belongs to: the single definition of membership.
fn labels(message: &Message) -> Vec<String> {
    let mut out = Vec::new();
    if message
        .history_cursor
        .as_deref()
        .is_some_and(|c| !c.is_empty())
        && message.expires_after_read_ms.is_some_and(|ms| ms != 0)
        && message.expires_at.is_none()
    {
        out.push(PENDING_TIMERS.to_owned());
    }
    if message.pinned == Some(true) && !message.deleted {
        out.push(pinned_label(&message.conversation_id));
    }
    for kind in GALLERY_KINDS {
        if has_gallery_items(message, kind) {
            out.push(media_label(kind, &message.conversation_id));
        }
    }
    out
}

/// What a side entry says, inside its seal.
#[derive(Serialize, Deserialize)]
struct Member {
    id: MessageId,
    seq: f64,
}

/// The message without any `blob:` URL: an object URL lives only as long as the process.
fn without_local_urls(message: &Message) -> Message {
    let mut message = message.clone();
    let previews = message.previews.iter_mut().flatten();
    for file in message
        .attachments
        .iter_mut()
        .chain(previews.filter_map(|p| p.image.as_mut()))
    {
        if file.url.as_deref().is_some_and(|u| u.starts_with("blob:")) {
            file.url = None;
        }
    }
    message
}

/// The attachment ids whose kept original `before` had and `after` no longer has.
fn dropped_originals<'a>(before: &'a Message, after: Option<&Message>) -> Vec<&'a str> {
    let kept =
        |id: &str| after.is_some_and(|m| m.attachments.iter().any(|a| a.original && a.id == id));
    before
        .attachments
        .iter()
        .filter(|a| a.original && !kept(&a.id))
        .map(|a| a.id.as_str())
        .collect()
}

pub(crate) fn limit_of(limit: usize) -> i64 {
    i64::try_from(limit).unwrap_or(i64::MAX)
}

/// A message row as stored.
pub(crate) struct Raw {
    pub(crate) id: Blind,
    chat: Blind,
    pub(crate) seq: f64,
    body: Vec<u8>,
}

impl Raw {
    pub(crate) fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            chat: row.get(1)?,
            seq: row.get(2)?,
            body: row.get(3)?,
        })
    }
}

/// A looked-up row: absent, there but unreadable (which counts as absent), or a message.
#[derive(Default)]
pub(crate) struct Found {
    pub(crate) row: bool,
    pub(crate) message: Option<Message>,
}

/// What one operation works with.
pub(crate) struct Ctx<'a> {
    pub(crate) db: &'a Connection,
    pub(crate) keys: &'a Keys,
    pub(crate) skipped: &'a mut u64,
}

impl Ctx<'_> {
    pub(crate) fn message_key(&self, id: &MessageId) -> Blind {
        self.keys.blind("message", id.as_str())
    }

    pub(crate) fn chat_key(&self, chat: &ConversationId) -> Blind {
        self.keys.blind("chat", chat.as_str())
    }

    pub(crate) fn skip(&mut self) {
        *self.skipped = self.skipped.saturating_add(1);
    }

    /// The message in a row; `None`, and counted, when it can't be read.
    pub(crate) fn decode(&mut self, raw: &Raw) -> Option<Message> {
        let message = self
            .keys
            .open_json::<Message>("messages", &[&raw.id, &raw.chat], &raw.body);
        if let Some(mut message) = message {
            // Rows written under a looser limit are cut on the way out.
            cap_message(&mut message);
            Some(message)
        } else {
            self.skip();
            None
        }
    }

    pub(crate) fn decode_all(&mut self, rows: &[Raw]) -> Vec<Message> {
        rows.iter().filter_map(|raw| self.decode(raw)).collect()
    }

    pub(crate) fn find(&mut self, id: &MessageId) -> Result<Found, HistoryError> {
        let key = self.message_key(id);
        let raw = self
            .db
            .prepare_cached("SELECT id, chat, seq, body FROM messages WHERE id = ?1")?
            .query_row([key], Raw::read)
            .optional()?;
        Ok(match raw {
            Some(raw) => Found {
                row: true,
                message: self.decode(&raw),
            },
            None => Found::default(),
        })
    }

    pub(crate) fn rows(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
    ) -> Result<Vec<Raw>, HistoryError> {
        let mut statement = self.db.prepare_cached(sql)?;
        let rows = statement.query_map(params, Raw::read)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn highest_and_lowest(&self) -> Result<(f64, f64), HistoryError> {
        Ok(self
            .db
            .prepare_cached("SELECT max_seq, min_seq FROM meta")?
            .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))?)
    }

    pub(crate) fn note_seq(&self, seq: f64) -> Result<(), HistoryError> {
        self.db
            .prepare_cached(
                "UPDATE meta SET min_seq = min(min_seq, ?1), max_seq = max(max_seq, ?1)",
            )?
            .execute([seq])?;
        Ok(())
    }

    /// Stores `message` over whatever `found` says is under its id.
    pub(crate) fn store(&mut self, found: &Found, message: &Message) -> Result<(), HistoryError> {
        let message = without_local_urls(message);
        let id = self.message_key(&message.id);
        let chat = self.chat_key(&message.conversation_id);
        let seq = message.seq.map_or(0.0, Seq::get);
        let body = self.keys.seal_json("messages", &[&id, &chat], &message)?;
        self.db
            .prepare_cached(
                "INSERT INTO messages (id, chat, seq, expires_at, body) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (id) DO UPDATE SET chat = ?2, seq = ?3, expires_at = ?4, body = ?5",
            )?
            .execute(params![id, chat, seq, message.expires_at, body])?;
        if found.row {
            self.db
                .prepare_cached("DELETE FROM mentions WHERE message = ?1")?
                .execute([id])?;
        }
        for contact in mentions_of(&message.ranges) {
            self.db
                .prepare_cached(
                    "INSERT OR IGNORE INTO mentions (contact, message) VALUES (?1, ?2)",
                )?
                .execute([self.keys.blind("contact", contact.as_str()), id])?;
        }
        if message.seq.is_some() {
            self.note_seq(seq)?;
        }
        self.maintain(found.message.as_ref(), Some(&message))
    }

    pub(crate) fn remove(&mut self, id: &MessageId) -> Result<(), HistoryError> {
        let found = self.find(id)?;
        if found.row {
            // Its mentions go by cascade.
            self.db
                .prepare_cached("DELETE FROM messages WHERE id = ?1")?
                .execute([self.message_key(id)])?;
        }
        self.maintain(found.message.as_ref(), None)
    }

    /// Side entries and kept originals follow the message from `before` to `after`.
    fn maintain(
        &mut self,
        before: Option<&Message>,
        after: Option<&Message>,
    ) -> Result<(), HistoryError> {
        let was = before.map(labels).unwrap_or_default();
        let is = after.map(labels).unwrap_or_default();
        if let Some(before) = before {
            for label in was.iter().filter(|l| !is.contains(l)) {
                let (set, entry) = self.side_keys(label, &before.id);
                self.db
                    .prepare_cached("DELETE FROM side WHERE set_key = ?1 AND entry = ?2")?
                    .execute([set, entry])?;
            }
            for attachment in dropped_originals(before, after) {
                self.db
                    .prepare_cached("DELETE FROM originals WHERE key = ?1")?
                    .execute([self.keys.blind("media", attachment)])?;
            }
        }
        let Some(after) = after else {
            return Ok(());
        };
        for label in &is {
            if !(was.contains(label) && before.is_some_and(|b| b.seq == after.seq)) {
                self.put_member(label, after)?;
            }
        }
        Ok(())
    }

    pub(crate) fn side_keys(&self, label: &str, id: &MessageId) -> (Blind, Blind) {
        (
            self.keys.blind("set", label),
            self.keys.blind("member", &format!("{label}\0{id}")),
        )
    }

    /// The readable entries of a side set, each with its entry key, and whether any were not.
    fn members(&mut self, label: &str) -> Result<(Vec<(Blind, Member)>, bool), HistoryError> {
        let set = self.keys.blind("set", label);
        let mut statement = self
            .db
            .prepare_cached("SELECT entry, body FROM side WHERE set_key = ?1")?;
        let rows = statement
            .query_map([set], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<(Blind, Vec<u8>)>>>()?;
        let mut out = Vec::with_capacity(rows.len());
        let mut damaged = false;
        for (entry, body) in rows {
            if let Some(member) = self
                .keys
                .open_json::<Member>("side", &[&set, &entry], &body)
            {
                out.push((entry, member));
            } else {
                damaged = true;
                self.skip();
            }
        }
        Ok((out, damaged))
    }

    fn put_member(&self, label: &str, message: &Message) -> Result<(), HistoryError> {
        let (set, entry) = self.side_keys(label, &message.id);
        let member = Member {
            id: message.id.clone(),
            seq: message.seq.map_or(0.0, Seq::get),
        };
        let body = self.keys.seal_json("side", &[&set, &entry], &member)?;
        self.db
            .prepare_cached(
                "INSERT OR REPLACE INTO side (set_key, entry, body) VALUES (?1, ?2, ?3)",
            )?
            .execute(params![set, entry, body])?;
        Ok(())
    }

    /// A side set is derived from the messages, so a damaged one is made again from them.
    fn rebuild(&mut self, label: &str) -> Result<(), HistoryError> {
        self.db.execute(
            "DELETE FROM side WHERE set_key = ?1",
            [self.keys.blind("set", label)],
        )?;
        let mut walk = Walk::new(None);
        loop {
            let rows = walk.next(self)?;
            for message in self.decode_all(&rows) {
                if labels(&message).iter().any(|l| l == label) {
                    self.put_member(label, &message)?;
                }
            }
            if rows.len() < SLICE {
                return Ok(());
            }
        }
    }

    /// Up to `limit` messages of a side set with `seq < before`, by seq. Each must still belong.
    pub(crate) fn side_messages(
        &mut self,
        label: &str,
        newest_first: bool,
        before: Option<Seq>,
        limit: usize,
        check: &dyn Fn() -> Result<(), HistoryError>,
    ) -> Result<Vec<Message>, HistoryError> {
        let (mut listed, damaged) = self.members(label)?;
        if damaged {
            self.rebuild(label)?;
            listed = self.members(label)?.0;
        }
        let mut members: Vec<(f64, Blind, MessageId)> = listed
            .into_iter()
            .filter(|(_, m)| before.is_none_or(|b| m.seq < b.get()))
            .map(|(_, m)| (m.seq, self.message_key(&m.id), m.id))
            .collect();
        members.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        if newest_first {
            members.reverse();
        }
        let mut out = Vec::new();
        for (_, _, id) in members {
            if out.len() >= limit {
                break;
            }
            check()?;
            if let Some(message) = self.find(&id)?.message
                && labels(&message).iter().any(|l| l == label)
            {
                out.push(message);
            }
        }
        Ok(out)
    }

    /// Takes a chat's messages out of the set all chats share.
    pub(crate) fn forget_timers(&mut self, chat: &Blind) -> Result<(), HistoryError> {
        let set = self.keys.blind("set", PENDING_TIMERS);
        for (entry, member) in self.members(PENDING_TIMERS)?.0 {
            let stays: bool = self
                .db
                .prepare_cached("SELECT count(*) FROM messages WHERE id = ?1 AND chat <> ?2")?
                .query_row([self.message_key(&member.id), *chat], |row| row.get(0))?;
            if !stays {
                self.db
                    .prepare_cached("DELETE FROM side WHERE set_key = ?1 AND entry = ?2")?
                    .execute([set, entry])?;
            }
        }
        Ok(())
    }

    /// Ascending by seq.
    pub(crate) fn page(
        &mut self,
        chat: &ConversationId,
        from: From,
        limit: usize,
    ) -> Result<Vec<Message>, HistoryError> {
        let key = self.chat_key(chat);
        let (bound, ascending) = match from {
            From::Newest => (f64::INFINITY, false),
            From::Before(seq) => (seq.get(), false),
            From::Oldest => (f64::NEG_INFINITY, true),
            From::After(seq) => (seq.get(), true),
        };
        let sql = if ascending {
            "SELECT id, chat, seq, body FROM messages WHERE chat = ?1 AND seq > ?2
             ORDER BY seq, id LIMIT ?3"
        } else {
            "SELECT id, chat, seq, body FROM messages WHERE chat = ?1 AND seq < ?2
             ORDER BY seq DESC, id DESC LIMIT ?3"
        };
        let rows = self.rows(sql, params![key, bound, limit_of(limit)])?;
        let mut messages = self.decode_all(&rows);
        if !ascending {
            messages.reverse();
        }
        Ok(messages)
    }
}
