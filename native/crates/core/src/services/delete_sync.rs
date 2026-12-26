//! "Delete for me" made on another of the user's devices, applied here. It is already done on the
//! phone, so nothing is sent back.
//!
//! A chat delete goes as in Signal Desktop: the newest named message that exists here is the end,
//! and everything up to it in arrival order goes; with none of them here, nothing does. Only a
//! full delete goes on to clear the system lines left, and only when no real message remains.
//!
//! What goes is also remembered for good (`DeletedMessages`), found or not: the phone's history
//! archive still holds it, and an import must not bring it back.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use snowdrop_domain::ids::{Millis, Seq};
use snowdrop_domain::message::{Attachment, MessageKind};
use snowdrop_domain::text::trim;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};
use snowdrop_history::{From, History, HistoryError};

use super::App;
use super::attachment_cleanup::AttachmentCleanup;
use super::deleted_messages::DeletedMessages;
use crate::backend::{ClearedChat, DeletedAttachment, DeletedForMe, MessageRef};
use crate::error::Result;

/// At most this many of a chat delete's ids are remembered, so one big chat cannot push every
/// other tombstone out.
pub const CHAT_TOMBSTONES_MAX: usize = 1_000;

const PAGE: usize = 200;

/// How many of a chat's newest messages are searched for an edited one named by the time of its
/// latest edit.
const EDIT_SCAN: usize = 1_000;

/// The ids of a deleted chat's messages worth remembering: the newest ones, newest first.
pub fn chat_tombstones(removed: &[Message]) -> Vec<MessageId> {
    let mut newest: Vec<&Message> = removed.iter().collect();
    newest.sort_by_key(|m| std::cmp::Reverse(m.sent_at));
    newest
        .into_iter()
        .take(CHAT_TOMBSTONES_MAX)
        .map(|m| m.id.clone())
        .collect()
}

/// Every message of a chat newest first, a page at a time, until `each` says to stop.
pub(super) fn each_newest_first(
    history: &mut History,
    chat: &ConversationId,
    mut each: impl FnMut(&mut History, Vec<Message>) -> Result<bool, HistoryError>,
) -> Result<(), HistoryError> {
    let mut from = From::Newest;
    loop {
        let mut page = history.page(chat, from, PAGE)?;
        let Some(oldest) = page.first().and_then(|m| m.seq) else {
            return Ok(());
        };
        from = From::Before(oldest);
        page.reverse();
        if !each(history, page)? {
            return Ok(());
        }
    }
}

/// What the rest of the app does about a message that is gone.
pub trait RemovalHooks {
    /// Whatever was said about it stops applying: unread reactions, notifications.
    fn announce_removed(&self, message: &Message);

    /// A replay of it must not bring it back.
    fn remember_purged(&self, id: &MessageId);

    /// The chat's preview was the removed message: find the one to show now.
    fn preview_after_removal(
        &self,
        chat: ConversationId,
        removed: MessageId,
    ) -> LocalBoxFuture<'static, Result<()>>;
}

/// Finds a chat's messages by author and sent time. Signal names a message by any of its
/// revisions' times, so the time of the latest edit matches too; earlier ones are not kept.
#[derive(Default)]
struct Finder {
    /// Per chat, its newest edited messages, read once on the first miss.
    edited: HashMap<ConversationId, HashMap<(ContactId, Millis), Message>>,
}

impl Finder {
    fn find(
        &mut self,
        history: &mut History,
        chat: &ConversationId,
        named: &MessageRef,
    ) -> Result<Option<Message>, HistoryError> {
        let id = MessageId::new(&named.author, named.sent_at);
        if let Some(found) = history.get(&id)?.filter(|m| m.conversation_id == *chat) {
            return Ok(Some(found));
        }
        if !self.edited.contains_key(chat) {
            let mut edited = HashMap::new();
            let mut scanned = 0;
            each_newest_first(history, chat, |_, page| {
                scanned += page.len();
                // Oldest first within the page, so the later of two wins.
                for m in page.into_iter().rev() {
                    if let Some(at) = m.edited_at {
                        edited.insert((m.author_id.clone(), at), m);
                    }
                }
                Ok(scanned < EDIT_SCAN)
            })?;
            self.edited.insert(chat.clone(), edited);
        }
        let key = (named.author.clone(), named.sent_at);
        Ok(self.edited.get(chat).and_then(|m| m.get(&key)).cloned())
    }
}

/// The newest by arrival of the named messages that are here.
fn newest(found: &[Option<Message>]) -> Option<Seq> {
    found.iter().flatten().filter_map(|m| m.seq).max()
}

#[derive(Clone)]
pub struct DeleteSyncService {
    app: Rc<App>,
    deleted: DeletedMessages,
    cleanup: AttachmentCleanup,
    hooks: Rc<dyn RemovalHooks>,
}

impl fmt::Debug for DeleteSyncService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeleteSyncService").finish_non_exhaustive()
    }
}

impl DeleteSyncService {
    pub fn new(
        app: Rc<App>,
        deleted: DeletedMessages,
        cleanup: AttachmentCleanup,
        hooks: Rc<dyn RemovalHooks>,
    ) -> Self {
        Self {
            app,
            deleted,
            cleanup,
            hooks,
        }
    }

    /// Applies a synced delete. A part that cannot be applied never stops the others.
    pub async fn apply(&self, what: DeletedForMe) {
        let mut finder = Finder::default();
        let mut named: IndexMap<ConversationId, IndexMap<MessageId, Message>> = IndexMap::new();
        // Named by the phone, found or not: the archive may bring in one that is not here yet.
        let mut gone = Vec::new();
        for (chat, message) in what.messages {
            gone.push(MessageId::new(&message.author, message.sent_at));
            match self.find(&mut finder, &chat, vec![message]).await {
                Ok(found) => {
                    for message in found.into_iter().flatten() {
                        gone.push(message.id.clone());
                        named
                            .entry(chat.clone())
                            .or_default()
                            .insert(message.id.clone(), message);
                    }
                }
                Err(error) => log::error!("a synced message delete failed: {:?}", error.kind),
            }
        }
        self.deleted.add_messages(&gone);
        for (chat, group) in named {
            let messages = group.into_values().collect();
            if let Err(error) = self.remove(&chat, messages).await {
                log::error!("a synced message delete failed: {:?}", error.kind);
            }
        }
        for cleared in what.chats {
            if let Err(error) = self.clear_chat(&mut finder, cleared, what.server_at).await {
                log::error!("a synced chat delete failed: {:?}", error.kind);
            }
        }
        for attachment in what.attachments {
            if let Err(error) = self.remove_attachment(&mut finder, attachment).await {
                log::error!("a synced attachment delete failed: {:?}", error.kind);
            }
        }
    }

    async fn find(
        &self,
        finder: &mut Finder,
        chat: &ConversationId,
        named: Vec<MessageRef>,
    ) -> Result<Vec<Option<Message>>> {
        let mut lent = std::mem::take(finder);
        let chat = chat.clone();
        let (back, found) = self
            .app
            .archive
            .run(move |history| {
                let found = named
                    .iter()
                    .map(|one| lent.find(history, &chat, one))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok((lent, found))
            })
            .await?;
        *finder = back;
        Ok(found)
    }

    async fn clear_chat(
        &self,
        finder: &mut Finder,
        cleared: ClearedChat,
        server_at: Option<Millis>,
    ) -> Result<()> {
        let ClearedChat {
            chat,
            newest: recent,
            newest_lasting,
            whole,
        } = cleared;
        let split = recent.len();
        let named: Vec<MessageRef> = recent.into_iter().chain(newest_lasting).collect();
        let found = self.find(finder, &chat, named.clone()).await?;
        // Remembered as "everything sent up to T is gone", T being the newest sent time named (the
        // stored copy's own, as an edit moves the time it is named by), found or not.
        let up_to = found
            .iter()
            .zip(&named)
            .map(|(found, named)| found.as_ref().map_or(named.sent_at, |m| m.sent_at))
            .max();
        if let Some(up_to) = up_to {
            self.deleted.clear_up_to(&chat, up_to, server_at);
        }
        let mut removed = Vec::new();
        let cutoff = newest(&found[..split]).or_else(|| newest(&found[split..]));
        if let Some(cutoff) = cutoff {
            removed = self
                .remove_where(
                    &chat,
                    move |m| m.seq.is_some_and(|seq| seq <= cutoff),
                    false,
                )
                .await?;
        }
        // A real message left (one still being sent counts) means the chat is not empty.
        if whole {
            removed.extend(self.remove_where(&chat, |_| true, true).await?);
        }
        // Each is remembered by id too, so a replay of exactly those stays gone.
        self.deleted.add_chat_messages(&chat_tombstones(&removed));
        Ok(())
    }

    /// Removes every stored message of the chat that `matches`, newest first, except an unsent
    /// one (it only exists here and is the user's to discard). With `if_emptied`, only when no
    /// real message is left.
    async fn remove_where(
        &self,
        chat: &ConversationId,
        matches: impl Fn(&Message) -> bool + Send + 'static,
        if_emptied: bool,
    ) -> Result<Vec<Message>> {
        let of = chat.clone();
        let removed = self
            .app
            .archive
            .run(move |history| {
                if if_emptied && history.latest_real(&of)?.is_some() {
                    return Ok(Vec::new());
                }
                let mut removed = Vec::new();
                each_newest_first(history, &of, |history, page| {
                    for m in page {
                        if !m.id.is_pending() && matches(&m) {
                            history.delete(&m.id)?;
                            removed.push(m);
                        }
                    }
                    Ok(true)
                })?;
                Ok(removed)
            })
            .await?;
        self.forget(chat, &removed).await?;
        Ok(removed)
    }

    async fn remove(&self, chat: &ConversationId, messages: Vec<Message>) -> Result<()> {
        let ids: Vec<MessageId> = messages.iter().map(|m| m.id.clone()).collect();
        self.app
            .archive
            .run(move |history| {
                for id in &ids {
                    history.delete(id)?;
                }
                Ok(())
            })
            .await?;
        self.forget(chat, &messages).await
    }

    /// Messages already gone from the history leave the rest of the app: the window (one change
    /// for all, so an open list keeps its place), the unread count and the preview.
    async fn forget(&self, chat: &ConversationId, messages: &[Message]) -> Result<()> {
        if messages.is_empty() {
            return Ok(());
        }
        self.cleanup.release(messages);
        let stores = &self.app.stores;
        let me = self.app.self_id();
        let preview = stores
            .conversations
            .get()
            .last_message(chat)
            .map(|m| m.id.clone());
        let ids: HashSet<&MessageId> = messages.iter().map(|m| &m.id).collect();
        if stores.messages.get().window(chat).is_some() {
            let ids: Vec<MessageId> = messages.iter().map(|m| m.id.clone()).collect();
            stores.messages.update(|m| m.remove(chat, &ids));
        }
        for message in messages {
            self.hooks.remember_purged(&message.id);
            if let Some(me) = &me {
                stores
                    .conversations
                    .update(|c| c.apply_removal(message, me));
            }
            self.hooks.announce_removed(message);
        }
        match preview.filter(|id| ids.contains(id)) {
            Some(removed) => {
                self.hooks
                    .preview_after_removal(chat.clone(), removed)
                    .await
            }
            None => Ok(()),
        }
    }

    /// One attachment removed from a message: it goes, and the message stays unless nothing is
    /// left to show.
    async fn remove_attachment(&self, finder: &mut Finder, named: DeletedAttachment) -> Result<()> {
        let found = self
            .find(finder, &named.chat, vec![named.message.clone()])
            .await?;
        let Some(message) = found.into_iter().flatten().next() else {
            return Ok(());
        };
        let Some(matches) = Matcher::of(&message.attachments, &named) else {
            return Ok(());
        };
        let chat = message.conversation_id.clone();
        let mut left = message.clone();
        left.attachments.retain(|a| !matches.matches(a));
        if shows_nothing(&left) {
            let as_named = MessageId::new(&named.message.author, named.message.sent_at);
            self.deleted.add_messages(&[message.id.clone(), as_named]);
            return self.remove(&chat, vec![message]).await;
        }
        let id = message.id.clone();
        let without = matches.clone();
        let updated = self
            .app
            .archive
            .run(move |history| {
                history.update(&id, |mut m| {
                    m.attachments.retain(|a| !without.matches(a));
                    m
                })
            })
            .await?;
        if updated.is_none() {
            return Ok(());
        }
        let stores = &self.app.stores;
        if stores.messages.get().message(&chat, &message.id).is_some() {
            stores.messages.update(|m| {
                m.update(&chat, &message.id, |m| {
                    m.attachments.retain(|a| !matches.matches(a));
                });
            });
        }
        let preview = stores.conversations.get().last_message(&chat).cloned();
        if let Some(mut preview) = preview.filter(|p| p.id == message.id) {
            Rc::make_mut(&mut preview)
                .attachments
                .retain(|a| !matches.matches(a));
            stores.conversations.update(|c| c.note_latest(preview));
        }
        // Only the removed attachments leave for good.
        let mut gone = message;
        gone.attachments.retain(|a| matches.matches(a));
        gone.previews = None;
        gone.custom_emoji = None;
        gone.sticker = None;
        gone.unshown_attachment_ids = None;
        self.cleanup.release([&gone]);
        Ok(())
    }
}

/// Which attachments a synced delete names: those with its client uuid, else those with its
/// digest. A hash of the plain file is never matched, as a received one does not carry it.
#[derive(Clone)]
enum Matcher {
    ClientUuid(String),
    Digest(String),
}

impl Matcher {
    fn of(attachments: &[Attachment], named: &DeletedAttachment) -> Option<Self> {
        let uuid = named.client_uuid.clone().map(Self::ClientUuid);
        let digest = named.digest.clone().map(Self::Digest);
        uuid.into_iter()
            .chain(digest)
            .find(|by| attachments.iter().any(|a| by.matches(a)))
    }

    fn matches(&self, attachment: &Attachment) -> bool {
        match self {
            Self::ClientUuid(uuid) => attachment.client_uuid.as_ref() == Some(uuid),
            Self::Digest(digest) => attachment.digest.as_ref() == Some(digest),
        }
    }
}

fn shows_nothing(m: &Message) -> bool {
    m.kind == MessageKind::Normal
        && trim(&m.body).is_empty()
        && m.attachments.is_empty()
        && m.sticker.is_none()
        && m.poll.is_none()
        && m.previews.as_ref().is_none_or(Vec::is_empty)
        && m.custom_emoji.as_ref().is_none_or(Vec::is_empty)
        && m.quote.is_none()
}
