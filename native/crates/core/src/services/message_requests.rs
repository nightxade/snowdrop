//! What the user can do with a message request: accept it, delete it, block it, and unblock what
//! they blocked. Each tells the backend first and only then changes what this device knows, so a
//! failure leaves the request as it was. Without the feature the answer is only local. The answers
//! given on the phone are applied here too.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::groups::{is_group_member, must_choose_new_admin};
use snowdrop_domain::ids::{ConversationKind, Millis, Seq};
use snowdrop_domain::text::strip_bidi_controls;
use snowdrop_domain::timeline_lines::{RequestAnswer as Said, request_answer_text};
use snowdrop_domain::{ContactId, ConversationId, MessageId};

use super::attachment_cleanup::AttachmentCleanup;
use super::delete_sync::{chat_tombstones, each_newest_first};
use super::deleted_messages::DeletedMessages;
use super::groups::mark_left;
use super::system_line::{SystemLine, add_local_system_line};
use super::{App, Queue};
use crate::backend::{Feature, PhoneAnswer, RequestAnswer};
use crate::error::Result;
use crate::store::Store;
use crate::stores::conversations::Unread;
use crate::stores::spaces::Spaces;

/// What answering a request needs of the rest of the app.
pub trait RequestHooks {
    /// Sends the read receipts that waited for an accept.
    fn send_held_receipts(&self, chat: ConversationId) -> LocalBoxFuture<'static, Result<()>>;

    /// A deleted request's stored messages are about to go: its sends in flight must not come
    /// back, and it must not stay open.
    fn conversation_deleted(&self, chat: &ConversationId);
}

/// An accept that is the newest answer to its chat: a second accept joins it while it runs.
struct PendingAccept {
    done: Rc<Cell<bool>>,
    answer: Shared<oneshot::Receiver<bool>>,
}

/// What the answers work on. The queues are kept apart from it, so that a job holding this does
/// not keep its own queue alive.
struct Core {
    app: Rc<App>,
    deleted: DeletedMessages,
    cleanup: AttachmentCleanup,
    spaces: Store<Spaces>,
    hooks: Rc<dyn RequestHooks>,
    /// When each chat was last answered, here or on the phone. A synced answer no newer than that
    /// is a replay of one already overtaken.
    answered: RefCell<HashMap<ConversationId, Millis>>,
}

struct Inner {
    core: Rc<Core>,
    /// The user's answers to one chat run one at a time, in the order given, so the last is the
    /// final state.
    queues: RefCell<HashMap<ConversationId, Queue>>,
    accepting: RefCell<HashMap<ConversationId, PendingAccept>>,
}

#[derive(Clone)]
pub struct MessageRequestService(Rc<Inner>);

impl fmt::Debug for MessageRequestService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MessageRequestService")
            .finish_non_exhaustive()
    }
}

impl MessageRequestService {
    pub fn new(
        app: Rc<App>,
        deleted: DeletedMessages,
        cleanup: AttachmentCleanup,
        spaces: Store<Spaces>,
        hooks: Rc<dyn RequestHooks>,
    ) -> Self {
        Self(Rc::new(Inner {
            core: Rc::new(Core {
                app,
                deleted,
                cleanup,
                spaces,
                hooks,
                answered: RefCell::default(),
            }),
            queues: RefCell::default(),
            accepting: RefCell::default(),
        }))
    }

    /// Whether the backend can block and unblock; menus hide the rest.
    pub fn can_block(&self) -> bool {
        self.0.core.app.can(Feature::Blocking)
    }

    /// Runs `answer` after the ones given before it for this chat. Its place is taken now, not
    /// when the result is first awaited.
    fn enqueue<F>(
        &self,
        chat: &ConversationId,
        answer: impl FnOnce(Rc<Core>, ConversationId) -> F + 'static,
    ) -> oneshot::Receiver<bool>
    where
        F: Future<Output = bool> + 'static,
    {
        let (tell, told) = oneshot::channel();
        let (core, of) = (Rc::clone(&self.0.core), chat.clone());
        let mut queues = self.0.queues.borrow_mut();
        queues.retain(|_, queue| queue.is_busy());
        queues
            .entry(chat.clone())
            .or_insert_with(|| Queue::new(&self.0.core.app.runtime))
            .push("answering a message request", async move {
                // Nobody has to be waiting.
                let _ = tell.send(answer(core, of).await);
                Ok(())
            });
        told
    }

    /// Any answer but an accept ends the join: a later accept is a new answer.
    fn other<G, F>(
        &self,
        chat: &ConversationId,
        answer: G,
    ) -> impl Future<Output = bool> + use<G, F>
    where
        G: FnOnce(Rc<Core>, ConversationId) -> F + 'static,
        F: Future<Output = bool> + 'static,
    {
        self.0.accepting.borrow_mut().remove(chat);
        let told = self.enqueue(chat, answer);
        async move { told.await.unwrap_or(false) }
    }

    /// Accepts a request: profile sharing starts, the phone is told, receipts go out.
    pub fn accept(&self, chat: &ConversationId) -> impl Future<Output = bool> + use<> {
        let mut accepting = self.0.accepting.borrow_mut();
        accepting.retain(|_, pending| !pending.done.get());
        let answer = accepting
            .entry(chat.clone())
            .or_insert_with(|| {
                let done = Rc::new(Cell::new(false));
                let finished = Rc::clone(&done);
                let told = self.enqueue(chat, async move |core, chat| {
                    let accepted = core.accept(chat).await;
                    finished.set(true);
                    accepted
                });
                PendingAccept {
                    done,
                    answer: told.shared(),
                }
            })
            .answer
            .clone();
        async move { answer.await.unwrap_or(false) }
    }

    /// Deletes a request: the sender is told nothing, a group is left, and the chat is gone.
    pub fn remove(&self, chat: &ConversationId) -> impl Future<Output = bool> + use<> {
        self.other(chat, async |core, chat| core.remove(chat).await)
    }

    /// Blocks the sender or group. The chat stays, shown as blocked; a group is also left, unless
    /// the user is its only admin.
    pub fn block(&self, chat: &ConversationId) -> impl Future<Output = bool> + use<> {
        self.other(chat, async |core, chat| core.block(chat).await)
    }

    /// Unblocking is accepting, as in Signal's own clients.
    pub fn unblock(&self, chat: &ConversationId) -> impl Future<Output = bool> + use<> {
        self.other(chat, async |core, chat| core.unblock(chat).await)
    }

    /// Finishes deletes whose stored messages could not be removed at the time. Run on every
    /// connect.
    pub async fn finish_deletes(&self) {
        self.0.core.finish_deletes().await;
    }

    /// An answer the user gave on their phone: the same local state and lines as answering here,
    /// and nothing is sent.
    ///
    /// Safe to replay, also after a restart. It is dropped when not newer than the chat's latest
    /// accept or delete stamp, and one that already holds writes the same lines under the same
    /// ids. A block's time is kept nowhere: a replayed block after a later unblock is caught
    /// because unblocking stamps an accept. The stamps are wall-clock times of two devices, so
    /// answers closer than their skew can be mis-ordered, which only ever ignores one.
    ///
    /// The blocked flag here is only a mirror: signal-cli applies the block to its own store
    /// from the same sync.
    pub async fn apply_synced(
        &self,
        chat: ConversationId,
        also_known_as: Option<ConversationId>,
        answer: PhoneAnswer,
        at: Millis,
    ) {
        let core = &self.0.core;
        let target = [Some(chat), also_known_as]
            .into_iter()
            .flatten()
            .find(|chat| core.known(chat));
        if let Some(chat) = target {
            core.apply_synced(chat, answer, at).await;
        }
    }
}

fn peer(chat: &ConversationId) -> Option<ContactId> {
    match chat.parts()? {
        (ConversationKind::Direct, peer) => Some(peer.into()),
        (ConversationKind::Group, _) => None,
    }
}

impl Core {
    fn listed(&self, chat: &ConversationId) -> Option<Rc<Conversation>> {
        self.app.stores.conversations.get().get(chat).cloned()
    }

    /// A chat on screen, or a person the backend lists, such as a blocked one with no chat.
    fn known(&self, chat: &ConversationId) -> bool {
        self.listed(chat).is_some()
            || peer(chat).is_some_and(|who| self.app.stores.contacts.get().get(&who).is_some())
    }

    fn is_blocked(&self, chat: &ConversationId) -> bool {
        match peer(chat) {
            Some(who) => {
                let contacts = self.app.stores.contacts.get();
                contacts.get(&who).is_some_and(|c| c.blocked)
            }
            None => self.listed(chat).is_some_and(|c| c.blocked),
        }
    }

    /// What the backend will report once it lists again.
    fn mark_blocked(&self, chat: &ConversationId, blocked: bool) {
        let stores = &self.app.stores;
        if let Some(who) = peer(chat) {
            let contact = stores.contacts.get().get(&who).cloned();
            if let Some(contact) = contact {
                let mut contact = Rc::unwrap_or_clone(contact);
                contact.blocked = blocked;
                stores.contacts.update(|c| c.upsert(contact));
            }
        } else if let Some(group) = self.listed(chat) {
            let mut group = Rc::unwrap_or_clone(group);
            group.blocked = blocked;
            stores.conversations.update(|c| c.upsert(group));
        }
    }

    /// Tells the backend, when it has `feature`; without it there is nothing to tell.
    async fn ask(
        &self,
        what: &'static str,
        feature: Feature,
        call: impl Future<Output = Result<()>>,
    ) -> bool {
        if !self.app.can(feature) {
            return true;
        }
        let answer = call.await;
        if let Err(error) = &answer {
            log::error!("could not {what}: {:?}", error.kind);
        }
        answer.is_ok()
    }

    fn answered_now(&self, chat: &ConversationId) {
        let now = self.app.runtime.now();
        self.answered.borrow_mut().insert(chat.clone(), now);
    }

    fn stamp_accepted(&self, chat: &ConversationId, at: Millis) {
        self.app.stores.local.update(|l| l.stamp_accepted(chat, at));
    }

    async fn accept(&self, chat: ConversationId) -> bool {
        if self.listed(&chat).is_none() {
            return false;
        }
        let call = self
            .app
            .backend
            .answer_request(&chat, RequestAnswer::Accept);
        if !self
            .ask("accept a message request", Feature::MessageRequests, call)
            .await
        {
            return false;
        }
        self.stamp_accepted(&chat, self.app.runtime.now());
        self.answered_now(&chat);
        self.note_answer(&chat, Said::Accepted, None).await;
        self.send_held_receipts(chat).await;
        true
    }

    async fn remove(&self, chat: ConversationId) -> bool {
        if self.listed(&chat).is_none() {
            return false;
        }
        let call = self
            .app
            .backend
            .answer_request(&chat, RequestAnswer::Delete);
        if !self
            .ask("delete a message request", Feature::MessageRequests, call)
            .await
        {
            return false;
        }
        self.answered_now(&chat);
        self.delete_locally(&chat, self.app.runtime.now()).await;
        true
    }

    async fn block(&self, chat: ConversationId) -> bool {
        if !self.known(&chat) {
            return false;
        }
        // Already blocked (on the phone, while a dialog was open): the backend is told again,
        // which changes nothing, and no second line goes into the chat.
        let already = self.is_blocked(&chat);
        let call = self.app.backend.set_blocked(&chat, true);
        if !self.ask("block", Feature::Blocking, call).await {
            return false;
        }
        self.mark_blocked(&chat, true);
        self.answered_now(&chat);
        if !already {
            self.note_answer(&chat, Said::Blocked, None).await;
        }
        self.clear_blocked_unread(&chat).await;
        self.leave_blocked_group(&chat).await;
        true
    }

    async fn unblock(&self, chat: ConversationId) -> bool {
        if !self.known(&chat) {
            return false;
        }
        let was = self.is_blocked(&chat);
        let call = self.app.backend.set_blocked(&chat, false);
        if !self.ask("unblock", Feature::Blocking, call).await {
            return false;
        }
        self.mark_blocked(&chat, false);
        self.answered_now(&chat);
        // Unblocked on the phone first: no second line.
        if was {
            self.note_answer(&chat, Said::Unblocked, None).await;
        }
        self.stamp_accepted(&chat, self.app.runtime.now());
        self.send_held_receipts(chat).await;
        true
    }

    async fn send_held_receipts(&self, chat: ConversationId) {
        if let Err(error) = self.hooks.send_held_receipts(chat).await {
            log::error!("read receipts after accepting failed: {:?}", error.kind);
        }
    }

    /// The local half of a delete: the chat is hidden, forgotten and its stored messages go.
    async fn delete_locally(&self, chat: &ConversationId, at: Millis) {
        let stores = &self.app.stores;
        // Hidden first: nothing the backend or the archive still names may bring it back.
        stores.local.update(|l| l.mark_deleted(chat, at));
        stores
            .conversations
            .update(|c| c.remove_many(std::slice::from_ref(chat)));
        // A group that messages again starts in Home, not where it had been filed.
        self.spaces.update(|s| s.unassign(chat));
        stores
            .conversations
            .update(|c| c.set_unread(chat, Unread::default()));
        stores.messages.update(|m| m.close_window(chat));
        self.hooks.conversation_deleted(chat);
        self.remove_stored(chat.clone()).await;
    }

    /// The stored messages of a deleted chat go; a failure is left for `finish_deletes`.
    async fn remove_stored(&self, chat: ConversationId) {
        let removed = self
            .app
            .archive
            .run(move |history| {
                // Read before they go: once gone, nothing says which attachments they had.
                let mut doomed = Vec::new();
                let read = each_newest_first(history, &chat, |_, page| {
                    doomed.extend(page.into_iter().rev());
                    Ok(true)
                });
                if read.is_err() {
                    log::error!("reading a deleted message request failed");
                }
                history.delete_conversation(&chat)?;
                Ok(doomed)
            })
            .await;
        match removed {
            Ok(doomed) => {
                self.cleanup.release(&doomed);
                self.deleted.add_chat_messages(&chat_tombstones(&doomed));
            }
            Err(error) => log::error!("deleting a message request failed: {:?}", error.kind),
        }
    }

    async fn finish_deletes(&self) {
        let chats: Vec<ConversationId> = self
            .app
            .stores
            .local
            .get()
            .deleted_chats()
            .cloned()
            .collect();
        for chat in chats {
            let of = chat.clone();
            match self.app.archive.run(move |h| h.count(&of)).await {
                Ok(0) => {}
                Ok(_) => self.remove_stored(chat).await,
                Err(error) => log::error!("deleting a message request failed: {:?}", error.kind),
            }
        }
    }

    async fn apply_synced(&self, chat: ConversationId, answer: PhoneAnswer, at: Millis) {
        use PhoneAnswer as P;
        if self
            .answered
            .borrow()
            .get(&chat)
            .is_some_and(|&last| at <= last)
        {
            return;
        }
        let (accepted_at, deleted_at) = {
            let local = self.app.stores.local.get();
            (local.accepted_at(&chat), local.deleted_at(&chat))
        };
        // Overtaken by a delete: nothing may bring the chat back or act on it.
        if deleted_at.is_some_and(|deleted| deleted > at) {
            return;
        }
        // Overtaken by a later accept of this chat. A report stands however late it is told.
        if answer != P::Spam && accepted_at.is_some_and(|accepted| accepted >= at) {
            return;
        }
        let blocked = self.is_blocked(&chat);
        match answer {
            P::Accept | P::UnblockAndAccept => {
                self.stamp_accepted(&chat, at);
                // Already a normal chat: only the stamp, so that a replay after a later block
                // stays dropped.
                if accepted_at.is_none() || blocked {
                    let said = if blocked {
                        self.mark_blocked(&chat, false);
                        Said::Unblocked
                    } else {
                        Said::Accepted
                    };
                    self.note_answer(&chat, said, Some(at)).await;
                }
            }
            P::Block | P::BlockAndSpam | P::BlockAndDelete => {
                if !blocked {
                    self.mark_blocked(&chat, true);
                    if answer != P::BlockAndDelete {
                        self.note_answer(&chat, Said::Blocked, Some(at)).await;
                        self.clear_blocked_unread(&chat).await;
                    }
                }
                if answer == P::BlockAndSpam {
                    self.note_reported(&chat, at).await;
                }
                if answer == P::BlockAndDelete {
                    self.delete_if_stale(&chat, at).await;
                }
            }
            P::Delete => self.delete_if_stale(&chat, at).await,
            P::Spam => self.note_reported(&chat, at).await,
        }
        self.answered.borrow_mut().insert(chat, at);
    }

    /// "Reported as spam", once per report however many syncs say so: the line's id comes from
    /// the report's time, so a replay finds it by one read.
    async fn note_reported(&self, chat: &ConversationId, at: Millis) {
        let Some(me) = self.app.self_id() else {
            return;
        };
        let id = MessageId::system(&me, at, "request-reported");
        match self.app.archive.run(move |h| h.get(&id)).await {
            Ok(Some(_)) => {}
            Ok(None) => self.note_answer(chat, Said::Reported, Some(at)).await,
            Err(error) => log::error!("noting a message request answer failed: {:?}", error.kind),
        }
    }

    /// Deletes the chat unless something newer than the phone's answer is in it.
    async fn delete_if_stale(&self, chat: &ConversationId, at: Millis) {
        if self.listed(chat).is_some_and(|c| c.last_activity_at <= at) {
            self.delete_locally(chat, at).await;
        }
    }

    /// The line for the user's own answer, in a chat that exists.
    async fn note_answer(&self, chat: &ConversationId, said: Said, at: Option<Millis>) {
        let (Some(listed), Some(me)) = (self.listed(chat), self.app.self_id()) else {
            return;
        };
        let person = peer(chat).and_then(|who| {
            let contacts = self.app.stores.contacts.get();
            contacts
                .get(&who)
                .map(|c| strip_bidi_controls(&c.name).into_owned())
        });
        let is_group = listed.kind == ConversationKind::Group;
        let tag = match said {
            Said::Accepted => "request-accepted",
            Said::Blocked => "request-blocked",
            Said::Unblocked => "request-unblocked",
            Said::Reported => "request-reported",
        };
        let text = request_answer_text(said, is_group, person.as_deref());
        let line = SystemLine {
            previewless: true,
            at,
            ..SystemLine::new(chat.clone(), me, text, tag)
        };
        if let Err(error) = add_local_system_line(&self.app, line).await {
            log::error!("noting a message request answer failed: {:?}", error.kind);
        }
    }

    /// A blocked person's messages are not left unread, as nobody can clear the badge by
    /// replying. Read on this device only: nothing is sent.
    async fn clear_blocked_unread(&self, chat: &ConversationId) {
        if peer(chat).is_none() {
            return;
        }
        let stores = &self.app.stores;
        stores.local.update(|l| l.set_marked_unread(chat, false));
        let cursor = stores.conversations.get().read_cursor(chat);
        let of = chat.clone();
        let latest = self
            .app
            .archive
            .run(move |h| h.list_after(&of, cursor.unwrap_or(Seq::from(0))))
            .await
            .map(|after| after.last().and_then(|m| m.seq));
        let read = match latest {
            Ok(None) => {
                stores
                    .conversations
                    .update(|c| c.set_unread(chat, Unread::default()));
                Ok(())
            }
            Ok(Some(latest)) => {
                let moved = stores
                    .conversations
                    .update(|c| c.mark_read(chat, latest, None));
                if moved {
                    let of = chat.clone();
                    self.app
                        .archive
                        .run(move |h| h.set_read_cursor(&of, latest))
                        .await
                } else {
                    Ok(())
                }
            }
            Err(error) => Err(error),
        };
        if let Err(error) = read {
            log::error!("clearing a blocked chat's unread failed: {:?}", error.kind);
        }
    }

    async fn leave_blocked_group(&self, chat: &ConversationId) {
        let Some(group) = self.listed(chat) else {
            return;
        };
        let me = self.app.self_id();
        let can_leave = self.app.can(Feature::Groups)
            && is_group_member(Some(&group), me.as_ref())
            && !must_choose_new_admin(Some(&group), me.as_ref());
        if !can_leave {
            return;
        }
        let call = self.app.backend.leave_group(chat, &[]);
        if self
            .ask("leave a blocked group", Feature::Groups, call)
            .await
        {
            mark_left(&self.app, chat);
        }
    }
}
