//! Pages a chat's history into its window.
//!
//! The history is the source of truth; a backend with its own backfills it where it runs out.
//! A window reaches the present or is detached around an older message (a search result, a reply
//! jump).
//!
//! Per chat: loading a page joins a page load under way. A jump (and so opening) drops whatever
//! is loading, so that an older answer can never overwrite a newer window. Whenever a load leaves
//! a window at the present, it then takes in what was stored while it was loading. What a load
//! has begun to write is finished even if the load is dropped.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::Shared;
use snowdrop_domain::ids::Seq;
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::message_ops::{
    has_legacy_history_sticker, merge_duplicate, upgrade_history_sticker,
};
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};
use snowdrop_history::{Batch, From, History, HistoryError};

use super::App;
use super::deleted_messages::DeletedMessages;
use super::early::Early;
use crate::backend::{Feature, HistoryBoundary, HistoryQuery};
use crate::error::Result;
use crate::runtime::Task;
use crate::stores::message_requests::accept_for_outgoing;

pub const PAGE_SIZE: usize = 50;

/// How many chats' windows [`HistoryService::open`] keeps at once.
pub const MAX_OPEN_CONVERSATIONS: usize = 8;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub page: usize,
    pub open: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            page: PAGE_SIZE,
            open: MAX_OPEN_CONVERSATIONS,
        }
    }
}

struct Core {
    app: Rc<App>,
    early: Rc<Early>,
    deleted: DeletedMessages,
    purge_past_due: Box<dyn Fn()>,
    limits: Limits,
    /// Loads under way per chat, for the loading flag.
    busy: RefCell<HashMap<ConversationId, usize>>,
    /// Old stickers already tried, so that a row that cannot be upgraded is not asked for again.
    upgrade_tried: RefCell<HashSet<MessageId>>,
}

/// A load under way; dropping it stops it.
struct Load {
    ended: Shared<oneshot::Receiver<()>>,
    _task: Task,
}

impl Load {
    fn running(&self) -> bool {
        self.ended.clone().now_or_never().is_none()
    }

    /// Waits until it has ended or been dropped.
    fn wait(&self) -> impl Future<Output = ()> + use<> {
        let ended = self.ended.clone();
        async move {
            // Nothing is ever sent: the sender going away is the end.
            let _ = ended.await;
        }
    }
}

#[derive(Default)]
struct Slot {
    jump: Option<Load>,
    page: Option<Load>,
}

struct Inner {
    core: Rc<Core>,
    loads: RefCell<HashMap<ConversationId, Slot>>,
    /// Most recently opened last.
    opened: RefCell<Vec<ConversationId>>,
}

#[derive(Clone)]
pub struct HistoryService(Rc<Inner>);

impl fmt::Debug for HistoryService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryService").finish_non_exhaustive()
    }
}

/// The chat shows as loading while one of these lives.
struct Busy {
    core: Rc<Core>,
    chat: ConversationId,
}

impl Busy {
    fn new(core: &Rc<Core>, chat: &ConversationId) -> Self {
        *core.busy.borrow_mut().entry(chat.clone()).or_default() += 1;
        let messages = &core.app.stores.messages;
        messages.update(|m| m.set_loading(chat, true));
        Self {
            core: Rc::clone(core),
            chat: chat.clone(),
        }
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        let left = {
            let mut busy = self.core.busy.borrow_mut();
            let left = busy.get(&self.chat).map_or(0, |n| n.saturating_sub(1));
            if left == 0 {
                busy.remove(&self.chat);
            } else {
                busy.insert(self.chat.clone(), left);
            }
            left
        };
        if left == 0 {
            let messages = &self.core.app.stores.messages;
            messages.update(|m| m.set_loading(&self.chat, false));
        }
    }
}

/// A page from the history, and whether it was filled, so that there may be more.
struct Page {
    messages: Vec<Message>,
    full: bool,
}

impl HistoryService {
    /// `purge_past_due` is asked to purge when a read brings up a message whose time is up.
    pub fn new(
        app: Rc<App>,
        early: Rc<Early>,
        deleted: DeletedMessages,
        purge_past_due: impl Fn() + 'static,
        limits: Limits,
    ) -> Self {
        Self(Rc::new(Inner {
            core: Rc::new(Core {
                app,
                early,
                deleted,
                purge_past_due: Box::new(purge_past_due),
                limits,
                busy: RefCell::default(),
                upgrade_tried: RefCell::default(),
            }),
            loads: RefCell::default(),
            opened: RefCell::default(),
        }))
    }

    fn core(&self) -> &Rc<Core> {
        &self.0.core
    }

    /// Opening a chat: notes the read position for the "new messages" divider, loads the newest
    /// page, and closes the window longest not opened if that makes too many.
    pub fn open(&self, chat: &ConversationId) -> impl Future<Output = ()> + use<> {
        self.touch(chat);
        self.snapshot_unread_marker(chat);
        self.ensure_loaded(chat)
    }

    /// The divider's marker for this visit is the read position as it is now. Also taken the
    /// moment a chat is selected, before the list first renders.
    pub fn snapshot_unread_marker(&self, chat: &ConversationId) {
        let stores = &self.core().app.stores;
        let cursor = stores.conversations.get().read_cursor(chat);
        stores.ui.update(|ui| ui.set_unread_marker(chat, cursor));
    }

    fn touch(&self, chat: &ConversationId) {
        let evicted: Vec<ConversationId> = {
            let mut opened = self.0.opened.borrow_mut();
            opened.retain(|held| held != chat);
            opened.push(chat.clone());
            let over = opened.len().saturating_sub(self.core().limits.open);
            opened.drain(..over).collect()
        };
        for chat in evicted {
            self.close_window(&chat);
        }
    }

    fn close_window(&self, chat: &ConversationId) {
        let messages = &self.core().app.stores.messages;
        messages.update(|m| m.close_window(chat));
        let dropped = self.0.loads.borrow_mut().remove(chat);
        drop(dropped);
    }

    /// Reads a window showing the present again: history may have been placed inside it.
    pub fn reload(&self, chat: &ConversationId) -> impl Future<Output = ()> + use<> {
        let shows_present = self
            .core()
            .app
            .stores
            .messages
            .get()
            .window(chat)
            .is_some_and(|w| w.loaded && w.at_present);
        let load = shows_present.then(|| self.jump_to_present(chat));
        async move {
            if let Some(load) = load {
                load.await;
            }
        }
    }

    fn is_loaded(&self, chat: &ConversationId) -> bool {
        let messages = self.core().app.stores.messages.get();
        messages.window(chat).is_some_and(|w| w.loaded)
    }

    /// Loads the newest page unless the chat is loaded or a jump is under way.
    pub fn ensure_loaded(&self, chat: &ConversationId) -> impl Future<Output = ()> + use<> {
        let wait = (!self.is_loaded(chat)).then(|| {
            let under_way = {
                let loads = self.0.loads.borrow();
                let jump = loads.get(chat).and_then(|slot| slot.jump.as_ref());
                jump.filter(|load| load.running()).map(Load::wait)
            };
            under_way.map_or_else(
                || self.jump_to_present(chat).left_future(),
                FutureExt::right_future,
            )
        });
        async move {
            if let Some(wait) = wait {
                wait.await;
            }
        }
    }

    /// Replaces the window with the newest page.
    pub fn jump_to_present(&self, chat: &ConversationId) -> impl Future<Output = ()> + use<> {
        let (core, of) = (Rc::clone(self.core()), chat.clone());
        self.jump(chat, async move {
            let (messages, has_more_before) = core.older_page(&of, None).await?;
            let store = &core.app.stores.messages;
            store.update(|m| m.replace_window(&of, messages, has_more_before, false));
            core.catch_up(&of).await
        })
    }

    /// Replaces the window with the history around a message. False if it is not here, or
    /// something else was jumped to meanwhile.
    pub fn jump_to(
        &self,
        chat: &ConversationId,
        id: &MessageId,
    ) -> impl Future<Output = bool> + use<> {
        let (this, chat, id) = (self.clone(), chat.clone(), id.clone());
        let get = {
            let id = id.clone();
            self.core().app.archive.run(move |h| h.get(&id))
        };
        async move {
            let found = match get.await {
                Ok(found) => found,
                Err(error) => {
                    log::error!("loading history failed: {:?}", error.kind);
                    return false;
                }
            };
            let target = this.core().drop_past_due(found.into_iter().collect()).pop();
            let Some(target) = target.filter(|m| m.conversation_id == chat) else {
                return false;
            };
            let Some(seq) = target.seq else {
                return false;
            };
            let applied = Rc::new(Cell::new(false));
            let (core, of, done) = (Rc::clone(this.core()), chat.clone(), Rc::clone(&applied));
            this.jump(&chat, async move {
                let half = core.limits.page.div_ceil(2);
                let [before, after] = core
                    .read_pages(&of, [From::Before(seq), From::After(seq)], half)
                    .await?;
                let has_more_before = before.full || core.app.can(Feature::History);
                let mut messages = before.messages;
                messages.push(target);
                messages.extend(after.messages);
                let store = &core.app.stores.messages;
                store.update(|m| m.replace_window(&of, messages, has_more_before, after.full));
                done.set(true);
                if after.full {
                    Ok(())
                } else {
                    core.catch_up(&of).await
                }
            })
            .await;
            applied.get()
        }
    }

    /// The first message of a chat, as far as it is stored here, whether it is loaded or not.
    pub fn first_message(
        &self,
        chat: &ConversationId,
    ) -> impl Future<Output = Option<MessageId>> + use<> {
        let (core, chat) = (Rc::clone(self.core()), chat.clone());
        async move {
            let oldest = core.read_pages(&chat, [From::Oldest], core.limits.page);
            let messages = match oldest.await {
                Ok([page]) => page.messages,
                Err(error) => {
                    log::error!("loading history failed: {:?}", error.kind);
                    return None;
                }
            };
            let normal = messages.iter().find(|m| m.kind == MessageKind::Normal);
            normal.or(messages.first()).map(|m| m.id.clone())
        }
    }

    /// Jumps to the first message after a read position that someone else sent. Answers with its
    /// id.
    pub fn jump_to_first_unread(
        &self,
        chat: &ConversationId,
        after: Seq,
        me: Option<ContactId>,
    ) -> impl Future<Output = Option<MessageId>> + use<> {
        let (this, chat) = (self.clone(), chat.clone());
        async move {
            let page = this
                .core()
                .read_pages(&chat, [From::After(after)], this.core().limits.page)
                .await;
            let [page] = match page {
                Ok(page) => page,
                Err(error) => {
                    log::error!("loading history failed: {:?}", error.kind);
                    return None;
                }
            };
            let theirs = |m: &&Message| {
                Some(&m.author_id) != me.as_ref() && m.kind == MessageKind::Normal && !m.deleted
            };
            let first = page
                .messages
                .iter()
                .find(theirs)
                .or(page.messages.first())?;
            let id = first.id.clone();
            this.jump_to(&chat, &id).await.then_some(id)
        }
    }

    /// Loads the page before the oldest loaded message.
    pub fn load_older(&self, chat: &ConversationId) -> impl Future<Output = ()> + use<> {
        let window = {
            let messages = self.core().app.stores.messages.get();
            messages.window(chat).filter(|w| w.loaded).map(|w| {
                let oldest = w.messages().first().cloned();
                (w.has_more_before, oldest)
            })
        };
        let wait = match window {
            None => Some(self.ensure_loaded(chat).left_future()),
            Some((false, _)) => None,
            Some((true, oldest)) => {
                let (core, of) = (Rc::clone(self.core()), chat.clone());
                let load = self.page(chat, async move {
                    let oldest = oldest.map(Rc::unwrap_or_clone);
                    let (messages, has_more) = core.older_page(&of, oldest).await?;
                    let store = &core.app.stores.messages;
                    store.update(|m| m.prepend_page(&of, messages, has_more));
                    Ok(())
                });
                Some(load.right_future())
            }
        };
        async move {
            if let Some(wait) = wait {
                wait.await;
            }
        }
    }

    /// Loads the page after the newest loaded message of a detached window.
    pub fn load_newer(&self, chat: &ConversationId) -> impl Future<Output = ()> + use<> {
        let newest = {
            let messages = self.core().app.stores.messages.get();
            messages
                .window(chat)
                .filter(|w| w.loaded && !w.at_present)
                .map(|w| w.messages().last().and_then(|m| m.seq))
        };
        let wait = newest.map(|newest| match newest {
            None => self.jump_to_present(chat).left_future(),
            Some(newest) => {
                let (core, of) = (Rc::clone(self.core()), chat.clone());
                let load = self.page(chat, async move {
                    let after = core.newest_seq(&of).unwrap_or(newest);
                    let [page] = core
                        .read_pages(&of, [From::After(after)], core.limits.page)
                        .await?;
                    let store = &core.app.stores.messages;
                    store.update(|m| m.append_page(&of, page.messages, page.full));
                    if page.full {
                        Ok(())
                    } else {
                        core.catch_up(&of).await
                    }
                });
                load.right_future()
            }
        });
        async move {
            if let Some(wait) = wait {
                wait.await;
            }
        }
    }

    fn start(
        &self,
        chat: &ConversationId,
        work: impl Future<Output = Result<()>> + 'static,
    ) -> Load {
        let busy = Busy::new(self.core(), chat);
        let (end, ended) = oneshot::channel::<()>();
        let task = self.core().app.runtime.spawn(async move {
            // Dropped in the reverse order: the chat stops loading before anyone waiting hears.
            let _end = end;
            let _busy = busy;
            if let Err(error) = work.await {
                log::error!("loading history failed: {:?}", error.kind);
            }
        });
        Load {
            ended: ended.shared(),
            _task: task,
        }
    }

    /// Drops every load of the chat and starts this one.
    fn jump<W: Future<Output = Result<()>> + 'static>(
        &self,
        chat: &ConversationId,
        work: W,
    ) -> impl Future<Output = ()> + use<W> {
        let load = self.start(chat, work);
        let wait = load.wait();
        let slot = Slot {
            jump: Some(load),
            page: None,
        };
        let dropped = self.0.loads.borrow_mut().insert(chat.clone(), slot);
        drop(dropped);
        wait
    }

    /// Joins the page load under way, or starts this one.
    fn page<W: Future<Output = Result<()>> + 'static>(
        &self,
        chat: &ConversationId,
        work: W,
    ) -> impl Future<Output = ()> + use<W> {
        let under_way = {
            let loads = self.0.loads.borrow();
            let page = loads.get(chat).and_then(|slot| slot.page.as_ref());
            page.filter(|load| load.running()).map(Load::wait)
        };
        under_way.map_or_else(
            || {
                let load = self.start(chat, work);
                let wait = load.wait();
                let mut loads = self.0.loads.borrow_mut();
                loads.entry(chat.clone()).or_default().page = Some(load);
                wait.left_future()
            },
            FutureExt::right_future,
        )
    }
}

impl Core {
    /// Runs `work` to its end even if whoever asked is dropped.
    fn finish<T: 'static, W: Future<Output = T> + 'static>(
        &self,
        work: W,
    ) -> impl Future<Output = Option<T>> + use<T, W> {
        let (tell, told) = oneshot::channel();
        self.app
            .runtime
            .spawn(async move {
                // Nobody has to be waiting.
                let _ = tell.send(work.await);
            })
            .detach();
        async move { told.await.ok() }
    }

    fn newest_seq(&self, chat: &ConversationId) -> Option<Seq> {
        let messages = self.app.stores.messages.get();
        messages.window(chat)?.messages().last()?.seq
    }

    /// Takes in what was stored since the page was read, until there is nothing newer.
    async fn catch_up(self: &Rc<Self>, chat: &ConversationId) -> Result<()> {
        loop {
            let at_present = {
                let messages = self.app.stores.messages.get();
                messages.window(chat).is_some_and(|w| w.at_present)
            };
            if !at_present {
                return Ok(());
            }
            let from = self.newest_seq(chat).map_or(From::Oldest, From::After);
            let [page] = self.read_pages(chat, [from], self.limits.page).await?;
            let fresh: Vec<Message> = {
                let messages = self.app.stores.messages.get();
                page.messages
                    .into_iter()
                    .filter(|m| messages.message(chat, &m.id).is_none())
                    .collect()
            };
            if fresh.is_empty() {
                return Ok(());
            }
            let store = &self.app.stores.messages;
            store.update(|m| m.append_page(chat, fresh, false));
            if !page.full {
                return Ok(());
            }
        }
    }

    /// Pages read together, so that nothing comes between them, brought up to date and without
    /// the messages whose time is up.
    async fn read_pages<const N: usize>(
        self: &Rc<Self>,
        chat: &ConversationId,
        from: [From; N],
        limit: usize,
    ) -> Result<[Page; N]> {
        let of = chat.clone();
        let raw = self
            .app
            .archive
            .run(move |history| {
                let mut pages = from.map(|_| Vec::new());
                for (page, from) in pages.iter_mut().zip(from) {
                    *page = history.page(&of, from, limit)?;
                }
                Ok(pages)
            })
            .await?;
        let mut pages = raw.map(|messages| Page {
            full: messages.len() == limit,
            messages,
        });
        for page in &mut pages {
            let messages = std::mem::take(&mut page.messages);
            page.messages = self.drop_past_due(self.upgrade_stickers(messages).await);
        }
        Ok(pages)
    }

    /// Leaves out the messages whose time is up, and has them purged.
    fn drop_past_due(&self, mut messages: Vec<Message>) -> Vec<Message> {
        let now = self.app.runtime.now();
        let before = messages.len();
        messages.retain(|m| m.expires_at.is_none_or(|at| at > now));
        if messages.len() != before {
            (self.purge_past_due)();
        }
        messages
    }

    /// The page before `oldest`, or the newest one, and whether there is more before it.
    async fn older_page(
        self: &Rc<Self>,
        chat: &ConversationId,
        oldest: Option<Message>,
    ) -> Result<(Vec<Message>, bool)> {
        let limit = self.limits.page;
        let from = oldest
            .as_ref()
            .and_then(|m| m.seq)
            .map_or(From::Newest, From::Before);
        let [local] = self.read_pages(chat, [from], limit).await?;
        if local.full {
            return Ok((local.messages, true));
        }
        let mut local = local.messages;
        // A deleted request stays deleted: nothing brings it back.
        let is_deleted = || self.app.stores.local.get().is_deleted(chat);
        if !self.app.can(Feature::History) || is_deleted() {
            return Ok((local, false));
        }
        let wanted = limit.saturating_sub(local.len());
        let mut boundary = local.first().cloned().or(oldest);
        loop {
            let query = HistoryQuery {
                before: boundary.as_ref().map(|m| HistoryBoundary {
                    cursor: m.history_cursor.clone().filter(|c| !c.is_empty()),
                    id: m.id.clone(),
                    sent_at: m.sent_at,
                }),
                limit: wanted,
            };
            let remote = self.app.remote_history(chat, query).await?;
            // The fetch is slow: the chat may have been deleted meanwhile.
            if is_deleted() {
                return Ok((local, false));
            }
            let newest = remote.messages.last().map(|m| m.sent_at);
            let first = remote.messages.first().cloned();
            let archived = self.deleted.keep(remote.messages);
            // A page of nothing but deleted messages is not the end.
            if archived.is_empty()
                && remote.has_more_before
                && let Some(first) = first
            {
                let cleared = self.deleted.cleared_up_to(chat);
                if cleared.zip(newest).is_some_and(|(to, at)| at <= to) {
                    return Ok((local, false));
                }
                boundary = Some(first);
                continue;
            }
            let store = self.finish(Rc::clone(self).store_older(archived));
            let mut messages = store.await.unwrap_or_else(|| Ok(Vec::new()))?;
            messages.append(&mut local);
            return Ok((messages, remote.has_more_before));
        }
    }

    async fn store_older(self: Rc<Self>, mut messages: Vec<Message>) -> Result<Vec<Message>> {
        let now = self.app.runtime.now();
        let held = self.early.ops.borrow_mut().apply(&mut messages, now);
        let stored = self
            .app
            .archive
            .run(move |h| h.upsert_many(messages, Batch::Older, merge_duplicate))
            .await;
        let stored = match stored {
            Ok(stored) => stored.messages,
            Err(error) => {
                self.early.ops.borrow_mut().restore(held);
                return Err(error);
            }
        };
        let me = self.app.self_id();
        let local = &self.app.stores.local;
        local.update(|l| accept_for_outgoing(l, me.as_ref(), &stored));
        Ok(self.drop_past_due(stored))
    }

    /// Brings rows stored before stickers had their own field up to date, as they are shown: each
    /// is read again from the archive and only its sticker content swapped in. What the archive
    /// cannot supply stays as it is and is not retried this session.
    async fn upgrade_stickers(self: &Rc<Self>, messages: Vec<Message>) -> Vec<Message> {
        if !self.app.can(Feature::HistoryArchive) {
            return messages;
        }
        let candidates: Vec<Message> = {
            let mut tried = self.upgrade_tried.borrow_mut();
            messages
                .iter()
                .filter(|m| has_legacy_history_sticker(m) && tried.insert(m.id.clone()))
                .cloned()
                .collect()
        };
        if candidates.is_empty() {
            return messages;
        }
        let core = Rc::clone(self);
        let upgrade = self.finish(async move {
            let remapped = core.app.backend.reread_archive(&candidates).await?;
            let write = move |h: &mut History| {
                let mut upgraded = HashMap::new();
                for remapped in remapped.iter().filter(|m| m.sticker.is_some()) {
                    let stored = h.update(&remapped.id, |mut existing| {
                        upgrade_history_sticker(&mut existing, remapped);
                        existing
                    })?;
                    upgraded.extend(stored.map(|m| (m.id.clone(), m)));
                }
                Ok::<_, HistoryError>(upgraded)
            };
            core.app.archive.run(write).await
        });
        match upgrade.await {
            Some(Ok(mut upgraded)) => messages
                .into_iter()
                .map(|m| upgraded.remove(&m.id).unwrap_or(m))
                .collect(),
            Some(Err(error)) => {
                log::error!("upgrading history stickers failed: {:?}", error.kind);
                messages
            }
            None => messages,
        }
    }
}
