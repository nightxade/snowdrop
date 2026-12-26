//! The first sync of a connection: lists contacts and chats, and gives each chat its place, its
//! preview and its read position from what is stored.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use futures_util::future::{try_join_all, try_join3};
use indexmap::IndexMap;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::message_ops::merge_duplicate;
use snowdrop_domain::{ContactId, ConversationId, Seq};
use snowdrop_history::{Batch, History};

use super::App;
use super::deleted_messages::DeletedMessages;
use super::directory::Directory;
use super::expiry::Expiry;
use super::read_state::ReadState;
use crate::backend::{Feature, HistoryQuery};
use crate::error::Result;
use crate::stores::message_requests::accept_for_outgoing;

/// Messages copied from the archive into a chat seen for the first time.
const SEED_PAGE: usize = 50;

pub(super) struct FirstSync<'a> {
    pub app: &'a Rc<App>,
    pub deleted: &'a DeletedMessages,
    pub directory: &'a Directory,
    pub expiry: &'a Expiry,
    pub reads: &'a ReadState,
    /// Contacts announced meanwhile: they are newer than the answers, which took a while.
    pub announced: &'a RefCell<Option<IndexMap<ContactId, Contact>>>,
    pub apply_contact: &'a dyn Fn(Contact),
}

struct Seeded {
    cursor: Seq,
    /// It has a message a person wrote.
    real: bool,
}

impl FirstSync<'_> {
    pub async fn run(&self) -> Result<()> {
        self.announced.replace(Some(IndexMap::new()));
        let done = self.list_and_seed().await;
        self.announced.take();
        done
    }

    async fn list_and_seed(&self) -> Result<()> {
        let (app, stores) = (self.app, &self.app.stores);
        let backend = &app.backend;
        let (me, contacts, listed) =
            try_join3(backend.me(), backend.contacts(), backend.conversations()).await?;
        let chats = self.directory.admit(listed);
        stores.session.update(|s| s.me = Some(me.clone()));
        stores
            .contacts
            .update(|c| c.upsert_many([me].into_iter().chain(contacts)));
        let announced = self.announced.borrow().clone();
        for contact in announced.into_iter().flat_map(IndexMap::into_values) {
            (self.apply_contact)(contact);
        }
        let mut cursors = app.archive.run(History::read_cursors).await?;
        self.accept_known(&chats, &cursors);
        stores
            .conversations
            .update(|c| c.upsert_many(chats.clone()));
        self.take_over_archived(&chats);

        self.expiry.recover_countdowns().await?;
        let seeds = chats
            .iter()
            .map(|c| self.seed(&c.id, cursors.get(&c.id).copied()));
        let seeds = try_join_all(seeds).await?;
        let mut seeded = Vec::with_capacity(chats.len());
        for (chat, Seeded { cursor, real }) in chats.into_iter().zip(seeds) {
            cursors.insert(chat.id.clone(), cursor);
            seeded.push((chat, real));
        }
        for stale in self.directory.drop_stale(&seeded) {
            cursors.remove(&stale);
            seeded.retain(|(chat, _)| chat.id != stale);
        }
        // Before anything is shown, so that nothing past its time is.
        self.expiry.purge().await?;
        stores.conversations.update(|c| c.set_read_cursors(cursors));
        for (chat, _) in &seeded {
            self.reads.recount(&chat.id).await?;
        }
        self.directory.ask_archive();
        Ok(())
    }

    /// The chats this device had before there were message requests stay accepted.
    fn accept_known(&self, chats: &[Conversation], cursors: &BTreeMap<ConversationId, Seq>) {
        let known = |c: &&Conversation| cursors.contains_key(&c.id);
        let known: Vec<_> = chats.iter().filter(known).map(|c| c.id.clone()).collect();
        self.directory.accept_known(&known);
    }

    /// A chat archived on the phone is archived here too, unless something was ever set for it here.
    fn take_over_archived(&self, chats: &[Conversation]) {
        let local = &self.app.stores.local;
        for chat in chats.iter().filter(|c| c.history_archived) {
            if local.get().conversation(&chat.id).is_none() {
                local.update(|l| l.set_archived(&chat.id, true));
            }
        }
    }

    async fn seed(&self, chat: &ConversationId, position: Option<Seq>) -> Result<Seeded> {
        let (app, stores) = (self.app, &self.app.stores);
        let from_archive = match self.copy_newest(chat).await? {
            Some(cursor) if position.is_none() => Some(cursor),
            _ => None,
        };
        let id = chat.clone();
        let known = position.or(from_archive);
        // Everything stored before this session counts as read where nothing else is known: what
        // arrives now is still held back.
        let (latest, real, cursor) = app
            .archive
            .run(move |h| {
                let latest = h.latest_preview(&id)?;
                let real = match &latest {
                    Some(m) if m.kind == MessageKind::Normal => latest.clone(),
                    _ => h.latest_real(&id)?,
                };
                let newest = latest.as_ref().and_then(|m| m.seq);
                let cursor = known.or(newest).unwrap_or(Seq::from(0));
                if position != Some(cursor) {
                    h.set_read_cursor(&id, cursor)?;
                }
                Ok((latest, real, cursor))
            })
            .await?;
        stores.conversations.update(|c| {
            if let Some(latest) = latest {
                c.note_latest(Rc::new(latest));
            }
            // A line of the system stands as the preview, but moves no chat.
            if let Some(real) = &real {
                c.bump_activity(chat, real.sent_at);
            }
        });
        Ok(Seeded {
            cursor,
            real: real.is_some(),
        })
    }

    /// Copies the newest messages of a chat with nothing stored from the archive. Answers with the
    /// read position there, if it is known.
    async fn copy_newest(&self, chat: &ConversationId) -> Result<Option<Seq>> {
        let app = self.app;
        let is_deleted = || app.stores.local.get().is_deleted(chat);
        if !app.can(Feature::History) || is_deleted() {
            return Ok(None);
        }
        let id = chat.clone();
        if app.archive.run(move |h| h.count(&id)).await? > 0 {
            return Ok(None);
        }
        let newest = HistoryQuery {
            before: None,
            limit: SEED_PAGE,
        };
        let page = match app.backend.history(chat, newest).await {
            Ok(page) => page,
            Err(error) => {
                // It only enriches the chat, which starts without it.
                log::warn!("the archive could not be read for a chat: {error}");
                return Ok(None);
            }
        };
        // Reading takes a while: the user may have deleted the chat meanwhile.
        if is_deleted() {
            return Ok(None);
        }
        let messages = self.deleted.keep(page.messages);
        let store = move |h: &mut History| h.upsert_many(messages, Batch::Newer, merge_duplicate);
        let copied = app.archive.run(store).await?.messages;
        let me = app.self_id();
        let local = &app.stores.local;
        local.update(|l| accept_for_outgoing(l, me.as_ref(), &copied));
        Ok(page.read_up_to.map(|at| {
            let read = copied.iter().rfind(|m| m.sent_at <= at);
            let before_all = || {
                let first = copied.first().and_then(|m| m.seq);
                Seq::new(first.map_or(1.0, Seq::get) - 1.0)
            };
            let cursor = read.and_then(|m| m.seq).or_else(before_all);
            cursor.unwrap_or(Seq::from(0))
        }))
    }
}
