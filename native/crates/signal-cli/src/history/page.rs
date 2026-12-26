//! The archive's pages: what a reply must hold before it is believed, and what is read from the
//! entries. The calls themselves are the backend's.

use std::collections::HashSet;
use std::fmt;

use serde_json::{Value, json};
use snowdrop_core::backend::HistoryPage;
use snowdrop_core::error::{ErrorKind, Result};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, Message};

use super::directory::BackupDirectory;
use super::record::{Record, decimal, decimal_of, invalid, part, sent_time, timestamp};
use crate::errors::failure;
use crate::params::Params;

pub const PAGE_SIZE: usize = 500;
/// Pages of a chat read, newest first, to find whether the user ever wrote in it. Beyond them it
/// is taken that they did not.
pub const OUTGOING_SCAN_PAGES: usize = 4;

#[derive(Clone, PartialEq)]
pub struct Entry {
    pub cursor: u64,
    pub frame: Value,
}

impl Entry {
    /// The entry's `chatItem`; `Null` for an entry of another kind.
    pub fn item(&self) -> &Value {
        self.frame.get("chatItem").unwrap_or(&Value::Null)
    }
}

#[derive(Clone, PartialEq)]
pub struct ArchivePage {
    pub archive_id: Option<String>,
    pub entries: Vec<Entry>,
    pub next_cursor: Option<u64>,
    pub has_more: bool,
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Entry")
    }
}

impl fmt::Debug for ArchivePage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ArchivePage({} entries)", self.entries.len())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadState {
    pub cursor: u64,
    pub expires_at: Option<Millis>,
    pub unavailable: bool,
}

/// A field that may be left out or `null`, but not be of another kind.
fn optional<'a>(record: &'a Record, key: &str) -> Option<&'a Value> {
    record.get(key).filter(|v| !v.is_null())
}

fn cursor(value: Option<&Value>) -> Result<u64> {
    let value = value.filter(|v| v.is_string());
    value
        .and_then(|v| decimal(Some(v)).ok()?.parse().ok())
        .ok_or_else(|| invalid("expected a decimal cursor"))
}

fn flag(record: &Record, key: &str) -> Result<bool> {
    record
        .get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| invalid("expected a boolean"))
}

pub fn parse_page(value: &Value) -> Result<ArchivePage> {
    let wrong = || invalid("not a page");
    let page = value.as_object().ok_or_else(wrong)?;
    let archive_id = optional(page, "archiveId")
        .map(|v| v.as_str().map(str::to_owned).ok_or_else(wrong))
        .transpose()?;
    let entries = page
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(wrong)?
        .iter()
        .map(|entry| {
            let entry = entry.as_object().ok_or_else(wrong)?;
            let frame = entry.get("frame").filter(|f| f.is_object());
            Ok(Entry {
                cursor: cursor(entry.get("cursor"))?,
                frame: frame.ok_or_else(wrong)?.clone(),
            })
        })
        .collect::<Result<_>>()?;
    Ok(ArchivePage {
        archive_id,
        entries,
        next_cursor: optional(page, "nextCursor")
            .map(|v| cursor(Some(v)))
            .transpose()?,
        has_more: flag(page, "hasMore")?,
    })
}

fn check_cursors(page: &ArchivePage, limit: usize) -> Result<()> {
    if page.entries.len() > limit {
        return Err(invalid("page exceeds requested limit"));
    }
    if page.has_more && (page.entries.is_empty() || page.next_cursor.is_none()) {
        return Err(invalid("continuation cursor did not advance"));
    }
    let mut previous = 0;
    for entry in &page.entries {
        if entry.cursor <= previous {
            return Err(invalid("page cursors are not strictly ascending"));
        }
        previous = entry.cursor;
    }
    Ok(())
}

fn object_of<const N: usize>(entries: [(&str, Option<Value>); N]) -> Params {
    entries
        .into_iter()
        .filter_map(|(key, value)| value.map(|v| (key.to_owned(), v)))
        .collect()
}

/// The directory of an archive, read page by page. A partial one is never handed out.
#[derive(Debug)]
pub struct DirectoryLoad {
    archive_id: Option<String>,
    after: u64,
    directory: BackupDirectory,
}

/// What a directory page led to.
#[derive(Debug)]
pub enum DirectoryStep {
    More(DirectoryLoad),
    Done {
        archive_id: String,
        directory: BackupDirectory,
    },
    /// There is no history to read.
    Nothing,
}

impl DirectoryLoad {
    pub fn new(self_id: ContactId) -> Self {
        Self {
            archive_id: None,
            after: 0,
            directory: BackupDirectory::new(self_id),
        }
    }

    /// The parameters of the next `getHistoryDirectory`.
    pub fn params(&self) -> Params {
        object_of([
            ("limit", Some(json!(PAGE_SIZE))),
            ("archiveId", self.archive_id.as_ref().map(|id| json!(id))),
            (
                "after",
                self.archive_id
                    .is_some()
                    .then(|| json!(self.after.to_string())),
            ),
        ])
    }

    /// Whether a `method-not-found` here only means the daemon has no history to give.
    pub fn is_first(&self) -> bool {
        self.archive_id.is_none()
    }

    pub fn accept(
        mut self,
        page: &ArchivePage,
        resolve: &dyn Fn(&str) -> String,
    ) -> Result<DirectoryStep> {
        let Some(archive_id) = page.archive_id.clone().filter(|id| !id.is_empty()) else {
            let empty = page.entries.is_empty() && !page.has_more;
            return if self.is_first() && empty {
                Ok(DirectoryStep::Nothing)
            } else {
                Err(invalid("missing archive id"))
            };
        };
        if self.archive_id.as_ref().is_some_and(|id| *id != archive_id) {
            return Err(invalid("archive changed during pagination"));
        }
        check_cursors(page, PAGE_SIZE)?;
        for entry in &page.entries {
            if entry.cursor <= self.after {
                return Err(invalid("directory cursor did not advance"));
            }
            let named = entry
                .frame
                .as_object()
                .is_some_and(|f| part(f, "recipient").is_some() || part(f, "chat").is_some());
            if !named {
                return Err(invalid("unexpected directory frame"));
            }
            self.directory.add(&entry.frame, resolve)?;
            self.after = entry.cursor;
        }
        if !page.entries.is_empty() && page.next_cursor != Some(self.after) {
            return Err(invalid("invalid directory cursor"));
        }
        Ok(if page.has_more {
            self.archive_id = Some(archive_id);
            DirectoryStep::More(self)
        } else {
            DirectoryStep::Done {
                archive_id,
                directory: self.directory,
            }
        })
    }
}

fn check_limit(limit: usize) -> Result<()> {
    if (1..=PAGE_SIZE).contains(&limit) {
        Ok(())
    } else {
        Err(failure(
            ErrorKind::InvalidParams,
            "History page limit must be between 1 and 500",
        ))
    }
}

/// The parameters of `getHistoryChat`: the entries before a cursor, or the newest.
pub fn chat_params(
    archive_id: &str,
    chat_id: &str,
    before: Option<u64>,
    limit: usize,
) -> Result<Params> {
    check_limit(limit)?;
    Ok(object_of([
        ("archiveId", Some(json!(archive_id))),
        ("chatId", Some(json!(chat_id))),
        ("limit", Some(json!(limit))),
        ("before", before.map(|b| json!(b.to_string()))),
    ]))
}

/// Checks the reply to [`chat_params`] against what was asked for.
pub fn check_chat_page(
    page: &ArchivePage,
    archive_id: &str,
    chat_id: &str,
    before: Option<u64>,
    limit: usize,
) -> Result<()> {
    if page.archive_id.as_deref() != Some(archive_id) {
        return Err(invalid("archive changed during pagination"));
    }
    check_cursors(page, limit)?;
    for entry in &page.entries {
        if before.is_some_and(|before| entry.cursor >= before) {
            return Err(invalid("chat cursor is outside the requested range"));
        }
        let item = entry.item().as_object();
        let of_chat = match item {
            Some(item) => decimal_of(item, "chatId")? == chat_id,
            None => false,
        };
        if !of_chat {
            return Err(invalid("unexpected chat frame"));
        }
    }
    let oldest = page.entries.first().map(|e| e.cursor);
    if oldest.is_some() && page.next_cursor != oldest {
        return Err(invalid("invalid chat continuation cursor"));
    }
    Ok(())
}

/// The newest real message's own time in a page, which is what orders a chat as the phone does.
/// System entries (a changed safety number, "joined Signal") do not count.
pub fn latest_message_at(page: &ArchivePage) -> Result<Option<Millis>> {
    for entry in page.entries.iter().rev() {
        let Some(item) = entry.item().as_object() else {
            continue;
        };
        if part(item, "updateMessage").is_some() {
            continue;
        }
        if let Some(at) = sent_time(item.get("dateSent"))? {
            return Ok(Some(at));
        }
    }
    Ok(None)
}

/// Whether the user sent a real message in this page: a chat they wrote in counts as accepted.
pub fn has_outgoing(page: &ArchivePage) -> bool {
    page.entries
        .iter()
        .filter_map(|e| e.item().as_object())
        .any(|item| part(item, "outgoing").is_some() && part(item, "updateMessage").is_none())
}

fn positive(cursors: &[u64]) -> Result<()> {
    let distinct: HashSet<&u64> = cursors.iter().collect();
    if cursors.is_empty() || cursors.len() > PAGE_SIZE || distinct.len() != cursors.len() {
        Err(failure(
            ErrorKind::InvalidParams,
            "History read requires 1..500 distinct cursors",
        ))
    } else if cursors.contains(&0) {
        Err(failure(
            ErrorKind::InvalidParams,
            "History cursors must be positive",
        ))
    } else {
        Ok(())
    }
}

/// The parameters of `readHistory` and `getHistoryReadState`.
pub fn read_params(archive_id: &str, cursors: &[u64]) -> Result<Params> {
    positive(cursors)?;
    let cursors: Vec<String> = cursors.iter().map(u64::to_string).collect();
    Ok(object_of([
        ("archiveId", Some(json!(archive_id))),
        ("cursors", Some(json!(cursors))),
    ]))
}

/// The reply to [`read_params`]: one state for each cursor asked about.
pub fn parse_read_states(value: &Value, asked: &[u64]) -> Result<Vec<ReadState>> {
    let wrong = || invalid("not a list of read states");
    let states = value
        .as_array()
        .ok_or_else(wrong)?
        .iter()
        .map(|state| {
            let state = state.as_object().ok_or_else(wrong)?;
            Ok(ReadState {
                cursor: cursor(state.get("cursor"))?,
                expires_at: optional(state, "expiresAt")
                    .map(|v| {
                        cursor(Some(v))?;
                        timestamp(Some(v))
                    })
                    .transpose()?,
                unavailable: flag(state, "unavailable")?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let answered: HashSet<u64> = states.iter().map(|s| s.cursor).collect();
    if states.len() != asked.len() || answered.len() != states.len() {
        return Err(invalid("read response omitted or duplicated a cursor"));
    }
    if answered.iter().any(|c| !asked.contains(c)) {
        return Err(invalid("read response returned an unrequested cursor"));
    }
    Ok(states)
}

/// The place in this archive a message's `history_cursor` names. `None` for another archive's.
pub fn boundary_cursor(archive_id: &str, history_cursor: &str) -> Option<u64> {
    let rest = history_cursor.strip_prefix(archive_id)?.strip_prefix(':')?;
    decimal(Some(&Value::String(rest.to_owned())))
        .ok()?
        .parse()
        .ok()
}

/// Gathers one page of a chat's history from as many pages of the archive as it takes: entries
/// that have expired or cannot be shown may fill a whole one.
pub struct HistoryFill {
    limit: usize,
    /// For messages stored before they had cursors: only those sent before this.
    sent_before: Option<Millis>,
    messages: Vec<Message>,
}

impl fmt::Debug for HistoryFill {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HistoryFill({} of {})", self.messages.len(), self.limit)
    }
}

impl HistoryFill {
    /// `sent_before` is used only when the boundary's place in the archive is not known.
    pub fn new(limit: usize, sent_before: Option<Millis>) -> Result<Self> {
        check_limit(limit)?;
        Ok(Self {
            limit,
            sent_before,
            messages: Vec::new(),
        })
    }

    /// Takes in the next older page, already converted, oldest first. `Some` when done; else read
    /// the page before its `next_cursor`.
    pub fn accept(&mut self, mut converted: Vec<Message>, has_more: bool) -> Option<HistoryPage> {
        if let Some(before) = self.sent_before {
            converted.retain(|m| m.sent_at < before);
        }
        let needed = self.limit - self.messages.len();
        let spare = converted.len() > needed;
        converted.drain(..converted.len().saturating_sub(needed));
        converted.append(&mut self.messages);
        self.messages = converted;
        (self.messages.len() == self.limit || !has_more).then(|| HistoryPage {
            messages: std::mem::take(&mut self.messages),
            has_more_before: has_more || spare,
            read_up_to: None,
        })
    }
}
