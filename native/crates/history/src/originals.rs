//! The full-quality copies of your own sent images.

use std::collections::BTreeSet;

use rusqlite::{OptionalExtension, params};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{Message, MessageId};

use crate::rows::Ctx;
use crate::walk::{SLICE, Walk};
use crate::{HistoryError, Progress, Scan, SentMedia};

/// What kept originals take up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub photos: u64,
    /// Their stored (sealed) size.
    pub bytes: u64,
}

/// What [`crate::History::drop_sent_originals`] removed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dropped {
    pub usage: Usage,
    /// The attachments whose `original` flag was cleared, for copies of the messages in memory.
    pub attachment_ids: Vec<String>,
}

/// The kept originals "free up space" may remove: photos, which keep a preview of their own. A copy
/// that is the file's only one (a voice note, a video, a file) is never offered.
fn original_ids(message: &Message) -> Vec<&str> {
    message
        .attachments
        .iter()
        .filter(|a| a.original && is_photo(&a.content_type))
        .map(|a| a.id.as_str())
        .collect()
}

fn is_photo(content_type: &str) -> bool {
    let lower = content_type.to_ascii_lowercase();
    let Some(subtype) = lower.strip_prefix("image/") else {
        return false;
    };
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    ["png", "jpg", "jpeg", "gif", "webp", "bmp"]
        .iter()
        .any(|known| {
            subtype
                .strip_prefix(known)
                .is_some_and(|rest| !rest.starts_with(word))
        })
}

impl Ctx<'_> {
    pub(crate) fn save_media(
        &mut self,
        message: &Message,
        item: &SentMedia,
    ) -> Result<(), HistoryError> {
        let key = self.keys.blind("media", &item.id);
        let chat = self.chat_key(&message.conversation_id);
        let body = self.keys.seal("media", &[&key, &chat], &item.data);
        self.db
            .prepare_cached(
                "INSERT OR REPLACE INTO originals (key, chat, body) VALUES (?1, ?2, ?3)",
            )?
            .execute(params![key, chat, body])?;
        Ok(())
    }

    pub(crate) fn read_media(&mut self, id: &str) -> Result<Option<Vec<u8>>, HistoryError> {
        let key = self.keys.blind("media", id);
        let row = self
            .db
            .prepare_cached("SELECT chat, body FROM originals WHERE key = ?1")?
            .query_row([key], |row| Ok((row.get(0)?, row.get::<_, Vec<u8>>(1)?)))
            .optional()?;
        let Some((chat, body)) = row else {
            return Ok(None);
        };
        let data = self.keys.open("media", &[&key, &chat], &body);
        if data.is_none() {
            self.skip();
        }
        Ok(data.map(|d| d.to_vec()))
    }

    /// The stored size of the copies under these ids; ids with no copy count nothing.
    fn size_of(&self, ids: &[&str], scan: &Scan<'_>) -> Result<Usage, HistoryError> {
        let mut usage = Usage::default();
        for id in ids {
            scan.check()?;
            let size = self
                .db
                .prepare_cached("SELECT length(body) FROM originals WHERE key = ?1")?
                .query_row([self.keys.blind("media", id)], |row| row.get::<_, u64>(0))
                .optional()?;
            if let Some(size) = size {
                usage.photos += 1;
                usage.bytes += size;
            }
        }
        Ok(usage)
    }

    /// The messages sent before `older_than` that carry removable originals.
    fn with_originals(
        &mut self,
        older_than: Millis,
        scan: &mut Scan<'_>,
    ) -> Result<Vec<(MessageId, Vec<String>)>, HistoryError> {
        scan.check()?;
        let total: u64 = self
            .db
            .query_row("SELECT count(*) FROM messages", [], |row| row.get(0))?;
        let mut found = Vec::new();
        let mut done = 0;
        let mut walk = Walk::new(None);
        loop {
            let rows = walk.next(self)?;
            for message in self.decode_all(&rows) {
                let ids = original_ids(&message);
                if message.sent_at < older_than && !ids.is_empty() {
                    let ids = ids.into_iter().map(str::to_owned).collect();
                    found.push((message.id, ids));
                }
            }
            if !rows.is_empty() {
                done += rows.len() as u64;
                scan.report(Progress::Scanned {
                    done: done.min(total),
                    total,
                });
            }
            if rows.len() < SLICE {
                return Ok(found);
            }
            scan.check()?;
        }
    }

    pub(crate) fn usage(
        &mut self,
        older_than: Option<Millis>,
        scan: &mut Scan<'_>,
    ) -> Result<Usage, HistoryError> {
        let Some(older_than) = older_than else {
            // Stored sizes only: nothing is decrypted.
            scan.check()?;
            return Ok(self.db.query_row(
                "SELECT count(*), coalesce(sum(length(body)), 0) FROM originals",
                [],
                |row| {
                    Ok(Usage {
                        photos: row.get(0)?,
                        bytes: row.get(1)?,
                    })
                },
            )?);
        };
        let found = self.with_originals(older_than, scan)?;
        let ids: Vec<&str> = found
            .iter()
            .flat_map(|(_, ids)| ids.iter().map(String::as_str))
            .collect();
        self.size_of(&ids, scan)
    }

    pub(crate) fn originals_candidates(
        &mut self,
        older_than: Millis,
        scan: &mut Scan<'_>,
    ) -> Result<Vec<MessageId>, HistoryError> {
        let found = self.with_originals(older_than, scan)?;
        Ok(found.into_iter().map(|(id, _)| id).collect())
    }

    /// One message's copies and flags, together. An unreadable message is left as it is.
    pub(crate) fn drop_originals(
        &mut self,
        id: &MessageId,
        older_than: Millis,
        dropped: &mut Dropped,
    ) -> Result<(), HistoryError> {
        let found = self.find(id)?;
        let Some(message) = &found.message else {
            return Ok(());
        };
        let listed = original_ids(message);
        if message.sent_at >= older_than || listed.is_empty() {
            return Ok(());
        }
        let size = self.size_of(&listed, &Scan::default())?;
        let ids: BTreeSet<&str> = listed.iter().copied().collect();
        let mut next = message.clone();
        for attachment in &mut next.attachments {
            if ids.contains(attachment.id.as_str()) {
                attachment.original = false;
            }
        }
        self.store(&found, &next)?;
        dropped.usage.photos += size.photos;
        dropped.usage.bytes += size.bytes;
        dropped
            .attachment_ids
            .extend(listed.into_iter().map(str::to_owned));
        Ok(())
    }
}
