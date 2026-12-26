//! The history imported when the device was linked, read through signal-cli.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use futures_util::FutureExt;
use serde_json::Value;
use snowdrop_core::Result;
use snowdrop_core::backend::{ArchiveRef, ArchiveState, HistoryPage, HistoryQuery};
use snowdrop_core::error::ErrorKind;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};

use crate::errors::failure;
use crate::files::{Download, Flights};
use crate::history::{
    ArchivePage, BackupDirectory, BackupItem, DirectoryLoad, DirectoryStep, HistoryFill,
    OUTGOING_SCAN_PAGES, PAGE_SIZE, backup_message, boundary_cursor, chat_params, check_chat_page,
    has_outgoing, latest_message_at, parse_page, parse_read_states, read_params,
};
use crate::rpc::Call;
use crate::session::Session;

/// How many entries the look for a chat's newest message reads first.
const LATEST_FIRST: usize = 8;

/// An opened archive.
pub(crate) struct Archive {
    pub id: String,
    pub directory: BackupDirectory,
    /// Only answers are kept: a failure is asked again.
    latest: RefCell<HashMap<String, Option<Millis>>>,
    outgoing: RefCell<HashMap<String, bool>>,
}

/// `None` inside: there is no history.
type Opened = Option<Rc<Archive>>;

#[derive(Default)]
pub(crate) struct Memory {
    opened: RefCell<Option<Opened>>,
    opening: Flights<Opened>,
    /// The unreadable history has been logged.
    pub warned: Cell<bool>,
}

fn invalid(message: &str) -> snowdrop_core::Error {
    failure(ErrorKind::InvalidResponse, format!("History: {message}"))
}

impl Session {
    pub async fn history_archive(self: &Rc<Self>) -> Result<Opened> {
        if let Some(opened) = self.archive.opened.borrow().as_ref() {
            return Ok(opened.clone());
        }
        let session = Rc::clone(self);
        let opening = self
            .archive
            .opening
            .join("", false, move || -> Download<Opened> {
                async move {
                    let opened = session.open_archive().await?;
                    session.archive.opened.replace(Some(opened.clone()));
                    Ok(opened)
                }
                .boxed_local()
            });
        opening.await
    }

    async fn open_archive(self: &Rc<Self>) -> Result<Opened> {
        // Names first, so that its chats are titled.
        self.contacts_soon().await;
        let mut load = DirectoryLoad::new(self.me_id());
        loop {
            let reply = self
                .call(Call::new("getHistoryDirectory", load.params()))
                .await;
            let reply = match reply {
                Err(e) if load.is_first() && e.kind == ErrorKind::MethodNotFound => {
                    return Ok(None);
                }
                reply => reply?,
            };
            let page = parse_page(&reply)?;
            let resolve = |id: &str| {
                let peers = self.peers.borrow();
                self.identity.borrow().resolve(peers.resolve(id)).to_owned()
            };
            match load.accept(&page, &resolve)? {
                DirectoryStep::More(next) => load = next,
                DirectoryStep::Done {
                    archive_id,
                    directory,
                } => {
                    return Ok(Some(Rc::new(Archive {
                        id: archive_id,
                        directory,
                        latest: RefCell::default(),
                        outgoing: RefCell::default(),
                    })));
                }
                DirectoryStep::Nothing => return Ok(None),
            }
        }
    }

    async fn chat_page(
        &self,
        archive: &Archive,
        chat: &str,
        before: Option<u64>,
        limit: usize,
    ) -> Result<ArchivePage> {
        let params = chat_params(&archive.id, chat, before, limit)?;
        let reply = self.call(Call::new("getHistoryChat", params)).await?;
        let page = parse_page(&reply)?;
        check_chat_page(&page, &archive.id, chat, before, limit)?;
        Ok(page)
    }

    fn converted(&self, archive: &Archive, cursor: u64, item: &Value) -> Result<Option<Message>> {
        let cursor = cursor.to_string();
        backup_message(&BackupItem {
            archive_id: &archive.id,
            cursor: &cursor,
            item,
            directory: &archive.directory,
            now: self.now(),
        })
    }

    /// The newest real message's time, for the order of the chats.
    pub async fn archive_latest(&self, archive: &Archive, chat: &str) -> Result<Option<Millis>> {
        if let Some(&known) = archive.latest.borrow().get(chat) {
            return Ok(known);
        }
        let (mut before, mut limit) = (None, LATEST_FIRST);
        let found = loop {
            let page = self.chat_page(archive, chat, before, limit).await?;
            if let Some(at) = latest_message_at(&page)? {
                break Some(at);
            }
            if !page.has_more {
                break None;
            }
            before = page.next_cursor;
            limit = PAGE_SIZE;
        };
        archive.latest.borrow_mut().insert(chat.to_owned(), found);
        Ok(found)
    }

    pub async fn archive_has_outgoing(self: &Rc<Self>, chat: &ConversationId) -> Result<bool> {
        let Some(archive) = self.history_archive().await? else {
            return Ok(false);
        };
        let Some(chat) = archive.directory.chat_id(chat)? else {
            return Ok(false);
        };
        if let Some(&known) = archive.outgoing.borrow().get(chat) {
            return Ok(known);
        }
        let mut before = None;
        let mut found = false;
        for _ in 0..OUTGOING_SCAN_PAGES {
            let page = self.chat_page(&archive, chat, before, PAGE_SIZE).await?;
            found = has_outgoing(&page);
            if found || !page.has_more {
                break;
            }
            before = page.next_cursor;
        }
        archive.outgoing.borrow_mut().insert(chat.to_owned(), found);
        Ok(found)
    }

    async fn find_cursor(
        &self,
        archive: &Archive,
        chat: &str,
        id: &MessageId,
    ) -> Result<Option<u64>> {
        let mut before = None;
        loop {
            let page = self.chat_page(archive, chat, before, PAGE_SIZE).await?;
            for entry in &page.entries {
                let message = self.converted(archive, entry.cursor, entry.item())?;
                if message.is_some_and(|m| m.id == *id) {
                    return Ok(Some(entry.cursor));
                }
            }
            if !page.has_more {
                return Ok(None);
            }
            before = page.next_cursor;
        }
    }

    pub async fn history(
        self: &Rc<Self>,
        chat: &ConversationId,
        query: HistoryQuery,
    ) -> Result<HistoryPage> {
        let Some(archive) = self.history_archive().await? else {
            return Ok(HistoryPage::default());
        };
        let Some(chat) = archive.directory.chat_id(chat)? else {
            return Ok(HistoryPage::default());
        };
        let mut before = None;
        let mut sent_before = None;
        if let Some(boundary) = &query.before {
            if let Some(cursor) = &boundary.cursor {
                let cursor = boundary_cursor(&archive.id, cursor)
                    .ok_or_else(|| invalid("archive changed during pagination"))?;
                before = Some(cursor);
            } else {
                before = self.find_cursor(&archive, chat, &boundary.id).await?;
                // A message newer than the archive, or stored before there were cursors.
                if before.is_none() {
                    sent_before = Some(boundary.sent_at);
                }
            }
        }
        let mut fill = HistoryFill::new(query.limit, sent_before)?;
        loop {
            let page = self.chat_page(&archive, chat, before, PAGE_SIZE).await?;
            let mut messages = Vec::new();
            for entry in &page.entries {
                messages.extend(self.converted(&archive, entry.cursor, entry.item())?);
            }
            if let Some(filled) = fill.accept(messages, page.has_more) {
                return Ok(filled);
            }
            // Expired or unknown entries may fill a whole page.
            before = page.next_cursor;
        }
    }

    pub async fn reread_archive(self: &Rc<Self>, stored: &[Message]) -> Result<Vec<Message>> {
        let Some(archive) = self.history_archive().await? else {
            return Ok(Vec::new());
        };
        let mut again = Vec::new();
        for old in stored {
            let cursor = old
                .history_cursor
                .as_deref()
                .and_then(|c| boundary_cursor(&archive.id, c));
            let Some(cursor) = cursor else { continue };
            let Some(chat) = archive.directory.chat_id(&old.conversation_id)? else {
                continue;
            };
            let after = cursor.saturating_add(1);
            let page = self.chat_page(&archive, chat, Some(after), 1).await?;
            let Some(entry) = page.entries.first().filter(|e| e.cursor == cursor) else {
                continue;
            };
            let message = self.converted(&archive, cursor, entry.item())?;
            again.extend(message.filter(|m| m.id == old.id));
        }
        Ok(again)
    }

    pub async fn read_states(
        self: &Rc<Self>,
        messages: &[ArchiveRef],
        mark: bool,
    ) -> Result<Vec<ArchiveState>> {
        if messages.is_empty() {
            return Ok(Vec::new());
        }
        let Some(archive) = self.history_archive().await? else {
            return Err(failure(ErrorKind::Io, "Imported history is unavailable"));
        };
        let mut ids: indexmap::IndexMap<u64, MessageId> = indexmap::IndexMap::new();
        for message in messages {
            let cursor = boundary_cursor(&archive.id, &message.cursor)
                .ok_or_else(|| failure(ErrorKind::Io, "History archive changed"))?;
            ids.insert(cursor, message.id.clone());
        }
        let cursors: Vec<u64> = ids.keys().copied().collect();
        let params = read_params(&archive.id, &cursors)?;
        let method = if mark {
            "readHistory"
        } else {
            "getHistoryReadState"
        };
        let reply = self.call(Call::new(method, params)).await?;
        let states = parse_read_states(&reply, &cursors)?;
        Ok(states
            .into_iter()
            .filter_map(|state| {
                Some(ArchiveState {
                    id: ids.get(&state.cursor)?.clone(),
                    expires_at: state.expires_at,
                    unavailable: state.unavailable,
                })
            })
            .collect())
    }

    /// The archive for a list, which shows without it: `true` when it can't be read.
    pub async fn archive_for_listing(self: &Rc<Self>) -> (Opened, bool) {
        match self.history_archive().await {
            Ok(opened) => (opened, false),
            Err(error) => {
                if !self.archive.warned.replace(true) {
                    log::warn!("the imported history can't be read: {error}");
                }
                (None, true)
            }
        }
    }

    pub fn archive_people(&self, archive: &Archive) -> Vec<snowdrop_domain::contact::Contact> {
        let me: ContactId = self.me_id();
        let mut people = archive.directory.contacts();
        people.retain(|c| c.id != me);
        people
    }
}
