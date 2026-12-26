//! What the user has read, and telling Signal about it.
//!
//! The event queue calls in here and never waits for the network: receipts go out behind it, one
//! at a time and in order, so that a slow one only delays later ones.

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_channel::oneshot;
use indexmap::IndexMap;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId, Seq};

use super::held_ops::{MAX as PARKED_MAX, MAX_PER_AUTHOR as PARKED_PER_AUTHOR, TTL as PARKED_TTL};
use super::{App, Queue};
use crate::backend::{Feature, MessageRef, ReadSummary, ReceiptOutcome, SyncOutcome};
use crate::emitter::Subscription;
use crate::error::Result;
use crate::stores::conversations::{Unread, compute_unread};
use crate::stores::privacy::PhonePrivacyState;

/// How long a stop waits for a receipt on its way.
const STOP_WAIT: Duration = Duration::from_secs(2);

/// Reads that could not be sent wait for a later try: this many messages in this many chats.
const FAILED_MESSAGES: usize = 200;
const FAILED_CHATS: usize = 100;

/// Reads to tell about.
struct Reads {
    messages: Vec<MessageRef>,
    /// The chat was accepted when they were read; the senders of a request are told nothing.
    accepted: bool,
    /// Where no receipt may go out, tell the user's own devices.
    sync_anyway: bool,
}

struct Parked {
    read_at: Option<Millis>,
    since: Millis,
}

struct Inner {
    app: Rc<App>,
    /// A countdown started that ends then.
    note_expiry: Box<dyn Fn(Millis)>,
    receipts: RefCell<Queue>,
    /// Read while the phone's settings were unknown.
    held: RefCell<Vec<(ConversationId, Reads)>>,
    /// Could not be sent, as the connection was down.
    failed: RefCell<IndexMap<ConversationId, Reads>>,
    /// Read on another device before the message came here.
    parked: RefCell<IndexMap<MessageRef, Parked>>,
    /// Chats that may hold someone's message whose countdown waits to be read, so that a moving
    /// read position only looks where there is something to start.
    timers_waiting: RefCell<HashSet<ConversationId>>,
    /// Reactions and votes seen, whose sync is on its way.
    activity_in_flight: RefCell<HashSet<(ConversationId, Millis)>>,
    privacy: RefCell<Option<Subscription>>,
}

/// Cheap to clone: the clones are the same service.
#[derive(Clone)]
pub struct ReadState(Rc<Inner>);

impl fmt::Debug for ReadState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReadState").finish_non_exhaustive()
    }
}

/// Receipts and syncs on their way.
#[derive(Debug, Default)]
pub struct Receipts(Vec<oneshot::Receiver<()>>);

impl Receipts {
    /// Waits until each went out, failed or was given up.
    pub async fn settled(self) {
        for receipt in self.0 {
            let _ = receipt.await;
        }
    }
}

impl ReadState {
    /// `note_expiry` hears when a message will expire whose countdown a read has started.
    pub fn new(app: Rc<App>, note_expiry: impl Fn(Millis) + 'static) -> Self {
        let receipts = RefCell::new(Queue::new(&app.runtime));
        let session = app.stores.session.clone();
        let this = Self(Rc::new(Inner {
            app,
            note_expiry: Box::new(note_expiry),
            receipts,
            held: RefCell::default(),
            failed: RefCell::default(),
            parked: RefCell::default(),
            timers_waiting: RefCell::default(),
            activity_in_flight: RefCell::default(),
            privacy: RefCell::default(),
        }));
        let weak = Rc::downgrade(&this.0);
        let known = session.watch(
            |s| s.phone_privacy != PhonePrivacyState::Pending,
            move |known| {
                if let (true, Some(this)) = (known, weak.upgrade()) {
                    Self(this).send_held();
                }
            },
        );
        this.0.privacy.replace(Some(known));
        this
    }

    /// Forgets what waits and drops what is on its way.
    pub fn stop(&self) {
        let this = &self.0;
        this.receipts.replace(Queue::new(&this.app.runtime));
        this.held.take();
        this.failed.take();
        this.parked.take();
        this.timers_waiting.take();
        this.activity_in_flight.take();
    }

    /// Waits for the receipts on their way, but not long for one that hangs.
    pub async fn finish_receipts(&self) {
        let idle = self.0.receipts.borrow().idle();
        self.0.app.runtime.timeout(STOP_WAIT, idle).await;
    }

    /// Someone else's disappearing message that nobody has read. An imported copy merged into a
    /// live one counts too: the archive's deadline only ever shortens this one.
    fn waits_for_read(&self, message: &Message) -> bool {
        message.expires_after_read_ms.is_some()
            && message.expires_at.is_none()
            && !message.deleted
            && !self.0.app.is_self(&message.author_id)
    }

    /// A message was stored.
    pub fn note_arrival(&self, message: &Message) {
        if self.waits_for_read(message) {
            let mut waiting = self.0.timers_waiting.borrow_mut();
            waiting.insert(message.conversation_id.clone());
        }
    }

    fn cursor(&self, chat: &ConversationId) -> Option<Seq> {
        self.0.app.stores.conversations.get().read_cursor(chat)
    }

    async fn list_after(&self, chat: &ConversationId, after: Option<Seq>) -> Result<Vec<Message>> {
        let chat = chat.clone();
        let after = after.unwrap_or(Seq::from(0));
        self.0
            .app
            .archive
            .run(move |h| h.list_after(&chat, after))
            .await
    }

    async fn store_cursor(&self, chat: &ConversationId, seq: Seq) -> Result<()> {
        let chat = chat.clone();
        self.0
            .app
            .archive
            .run(move |h| h.set_read_cursor(&chat, seq))
            .await
    }

    fn set_cursor(&self, chat: &ConversationId, seq: Seq) {
        let conversations = &self.0.app.stores.conversations;
        conversations.update(|c| c.set_read_cursors([(chat.clone(), seq)]));
    }

    /// History placed among stored messages, after linking again, is read as the phone says and
    /// not as its place says: what the phone had not read moves the cursor below it, and what it
    /// had read just past the cursor moves the cursor over it.
    pub async fn settle_placed(&self, chat: &ConversationId, placed: &[Message]) -> Result<()> {
        if let Some(cursor) = self.cursor(chat) {
            let first_unread = placed
                .iter()
                .filter(|m| m.phone_unread)
                .filter_map(|m| m.seq)
                .filter(|seq| *seq <= cursor)
                .min();
            let next = if let Some(first) = first_unread {
                // Closer under it than any two placed messages are to each other.
                Seq::new(first.get() - 2_f64.powi(-30)).unwrap_or(first)
            } else {
                let read: HashSet<&MessageId> = placed
                    .iter()
                    .filter(|m| !m.phone_unread)
                    .map(|m| &m.id)
                    .collect();
                let after = self.list_after(chat, Some(cursor)).await?;
                after
                    .iter()
                    .take_while(|m| read.contains(&m.id) || self.0.app.is_self(&m.author_id))
                    .map_while(|m| m.seq)
                    .last()
                    .unwrap_or(cursor)
            };
            if next != cursor {
                self.set_cursor(chat, next);
                self.store_cursor(chat, next).await?;
            }
        }
        self.recount(chat).await
    }

    /// Counts what is unread again, reading only that.
    pub async fn recount(&self, chat: &ConversationId) -> Result<()> {
        let Some(me) = self.0.app.self_id() else {
            return Ok(());
        };
        let cursor = Some(self.cursor(chat).unwrap_or(Seq::from(0)));
        let after = self.list_after(chat, cursor).await?;
        for message in &after {
            self.note_arrival(message);
        }
        let unread = compute_unread(&after, &me, cursor);
        let conversations = &self.0.app.stores.conversations;
        conversations.update(|c| c.set_unread(chat, unread));
        Ok(())
    }

    /// Marks everything in a chat as read. Done once that is stored; the receipts are on their way.
    pub async fn mark_read(&self, chat: &ConversationId) -> Result<Receipts> {
        let stores = &self.0.app.stores;
        // The user's own "unread" mark tells nobody and always ends here.
        stores.local.update(|l| l.set_marked_unread(chat, false));
        let mut receipts = Receipts::default();
        receipts.0.extend(self.sync_activity(chat));

        let cursor = Some(self.cursor(chat).unwrap_or(Seq::from(0)));
        let unread = self.list_after(chat, cursor).await?;
        // All of these are about to be read; one that comes later is noted again.
        self.0.timers_waiting.borrow_mut().remove(chat);
        let Some(latest) = unread.last().and_then(|m| m.seq) else {
            if receipts.0.is_empty() {
                log::info!("read sync skipped: nothing unread");
            }
            stores
                .conversations
                .update(|c| c.set_unread(chat, Unread::default()));
            return Ok(receipts);
        };
        let me = self.0.app.self_id();
        // Only what was read comes off the badge: more may have been counted meanwhile.
        let read = me.as_ref().map(|me| compute_unread(&unread, me, cursor));
        if !stores
            .conversations
            .update(|c| c.mark_read(chat, latest, read))
        {
            log::info!("read sync skipped: already read");
            return Ok(receipts);
        }
        self.store_cursor(chat, latest).await?;
        self.start_countdowns(&unread, None).await?;

        let from_others =
            |m: &&Message| m.kind == MessageKind::Normal && Some(&m.author_id) != me.as_ref();
        let messages: Vec<_> = unread
            .iter()
            .filter(from_others)
            .map(MessageRef::to)
            .collect();
        if messages.is_empty() {
            log::info!("read sync skipped: nothing from others");
            return Ok(receipts);
        }
        // The user's devices always hear of it. A request is read without telling its sender: their
        // receipts go out if the user accepts (`send_held_back`).
        let accepted = self.0.app.request_state(chat) == MessageRequestState::Accepted;
        let reads = Reads {
            messages,
            accepted,
            sync_anyway: true,
        };
        receipts.0.push(self.tell_in_order(chat, reads));
        Ok(receipts)
    }

    /// The user wrote on another device: they have read up to there.
    pub async fn note_own_message(&self, message: &Message) -> Result<()> {
        let Some(seq) = message.seq else {
            return Ok(());
        };
        let chat = &message.conversation_id;
        let before = self.cursor(chat);
        let conversations = &self.0.app.stores.conversations;
        if conversations.update(|c| c.mark_read(chat, seq, None)) {
            self.store_cursor(chat, seq).await?;
            self.start_countdowns_between(chat, before, seq, Some(message.sent_at))
                .await?;
        }
        Ok(())
    }

    /// Another device read these.
    pub async fn read_elsewhere(&self, messages: &[MessageRef], at: Option<Millis>) -> Result<()> {
        let app = &self.0.app;
        let mut others = Vec::new();
        for message in messages {
            if app.is_self(&message.author) {
                // Reactions or votes on a message of ours were seen there. That says nothing about
                // the messages around it.
                app.stores
                    .local
                    .update(|l| l.drop_unread_activity(message.sent_at));
            } else {
                others.push(message.clone());
            }
        }
        let places = {
            let ids: Vec<_> = others.iter().map(MessageRef::id).collect();
            let find = move |h: &mut snowdrop_history::History| {
                let place = |m: Message| (m.conversation_id, m.seq);
                ids.iter()
                    .map(|id| Ok(h.get(id)?.map(place)))
                    .collect::<Result<Vec<_>, _>>()
            };
            app.archive.run(find).await?
        };
        let mut furthest: IndexMap<ConversationId, Seq> = IndexMap::new();
        for (message, place) in others.into_iter().zip(places) {
            match place {
                Some((chat, Some(seq))) => {
                    let known = furthest.entry(chat).or_insert(seq);
                    *known = seq.max(*known);
                }
                Some((_, None)) => {}
                None => self.park(message, at),
            }
        }
        for (chat, seq) in furthest {
            let before = self.cursor(&chat);
            // Nothing read yet counts as 0, below which only placed history lies.
            if before.unwrap_or(Seq::from(0)) >= seq {
                continue;
            }
            self.set_cursor(&chat, seq);
            self.store_cursor(&chat, seq).await?;
            self.start_countdowns_between(&chat, before, seq, at)
                .await?;
            self.recount(&chat).await?;
        }
        Ok(())
    }

    fn park(&self, message: MessageRef, read_at: Option<Millis>) {
        let since = self.0.app.runtime.now();
        let mut parked = self.0.parked.borrow_mut();
        parked.retain(|_, p| since - p.since <= PARKED_TTL);
        parked.shift_remove(&message);
        let author = message.author.clone();
        parked.insert(message, Parked { read_at, since });
        if parked.keys().filter(|m| m.author == author).count() > PARKED_PER_AUTHOR
            && let Some(oldest) = parked.keys().position(|m| m.author == author)
        {
            parked.shift_remove_index(oldest);
        }
        if parked.len() > PARKED_MAX {
            parked.shift_remove_index(0);
        }
    }

    /// Whether another device read this message before it came here.
    pub fn was_read_elsewhere(&self, message: &Message) -> bool {
        self.0
            .parked
            .borrow()
            .contains_key(&MessageRef::to(message))
    }

    /// Applies such a read, before the message is counted as unread.
    pub async fn claim_read(&self, message: &Message) -> Result<()> {
        let message = MessageRef::to(message);
        let parked = self.0.parked.borrow_mut().shift_remove(&message);
        match parked {
            Some(p) if self.0.app.runtime.now() - p.since <= PARKED_TTL => {
                self.read_elsewhere(&[message], p.read_at).await
            }
            _ => Ok(()),
        }
    }

    /// Starts the countdowns among `messages`, which were just read: from now, or from when they
    /// were read elsewhere, but never from the future.
    async fn start_countdowns(&self, messages: &[Message], read_at: Option<Millis>) -> Result<()> {
        let app = &self.0.app;
        let waiting: Vec<_> = messages
            .iter()
            .filter(|m| self.waits_for_read(m))
            .map(|m| m.id.clone())
            .collect();
        if waiting.is_empty() {
            return Ok(());
        }
        let now = app.runtime.now();
        let from = read_at.unwrap_or(now).min(now);
        let begun = app
            .archive
            .run(move |h| {
                let mut begun = Vec::with_capacity(waiting.len());
                for id in &waiting {
                    begun.extend(h.update(id, |mut m| {
                        if m.expires_at.is_none()
                            && let Some(lasts) = m.expires_after_read_ms.take()
                        {
                            m.expires_at = Some(from + lasts);
                        }
                        m
                    })?);
                }
                Ok(begun)
            })
            .await?;
        for message in begun {
            let Some(ends) = message.expires_at else {
                continue;
            };
            let (chat, id) = (message.conversation_id.clone(), message.id.clone());
            app.stores
                .messages
                .update(|m| m.update(&chat, &id, |held| *held = message));
            (self.0.note_expiry)(ends);
        }
        Ok(())
    }

    /// The same for what the read position just passed.
    async fn start_countdowns_between(
        &self,
        chat: &ConversationId,
        after: Option<Seq>,
        up_to: Seq,
        read_at: Option<Millis>,
    ) -> Result<()> {
        if !self.0.timers_waiting.borrow().contains(chat) {
            return Ok(());
        }
        let mut passed = self.list_after(chat, after).await?;
        let rest = passed.split_off(passed.partition_point(|m| m.seq.is_none_or(|s| s <= up_to)));
        self.start_countdowns(&passed, read_at).await?;
        if !rest.iter().any(|m| self.waits_for_read(m)) {
            self.0.timers_waiting.borrow_mut().remove(chat);
        }
        Ok(())
    }

    /// The user accepted a request: its senders now get the receipts for what was read, as from
    /// Signal Desktop. Unread messages get theirs when they are read.
    pub async fn send_held_back(&self, chat: &ConversationId) -> Result<Receipts> {
        let Some(cursor) = self.cursor(chat) else {
            return Ok(Receipts::default());
        };
        let all = self.list_after(chat, None).await?;
        let messages: Vec<_> = all
            .iter()
            .filter(|m| {
                m.kind == MessageKind::Normal
                    && !m.deleted
                    && m.seq.is_some_and(|seq| seq <= cursor)
                    && !self.0.app.is_self(&m.author_id)
            })
            .map(MessageRef::to)
            .collect();
        if messages.is_empty() {
            return Ok(Receipts::default());
        }
        // The user's devices heard of these reads when they happened.
        let reads = Reads {
            messages,
            accepted: true,
            sync_anyway: false,
        };
        Ok(Receipts(vec![self.tell_in_order(chat, reads)]))
    }

    /// The phone's settings are known: what waited for them goes out or is dropped.
    fn send_held(&self) {
        for (chat, reads) in self.0.held.take() {
            self.tell_later(&chat, reads);
        }
    }

    /// The connection is back: tries again what could not be sent.
    pub fn send_failed_again(&self) {
        for (chat, reads) in self.0.failed.take() {
            self.tell_later(&chat, reads);
        }
    }

    /// Reads that waited go out as the chat is now: one blocked meanwhile gets no receipt.
    fn tell_later(&self, chat: &ConversationId, mut reads: Reads) {
        reads.accepted &= self.0.app.request_state(chat) == MessageRequestState::Accepted;
        // Nobody waits for these.
        drop(self.tell_in_order(chat, reads));
    }

    fn in_order(&self, work: impl Future<Output = ()> + 'static) -> oneshot::Receiver<()> {
        let (done, wait) = oneshot::channel();
        self.0
            .receipts
            .borrow()
            .push("telling about a read", async move {
                work.await;
                let _ = done.send(());
                Ok(())
            });
        wait
    }

    fn tell_in_order(&self, chat: &ConversationId, reads: Reads) -> oneshot::Receiver<()> {
        let (this, chat) = (self.clone(), chat.clone());
        self.in_order(async move { this.tell(chat, reads).await })
    }

    /// Sends receipts to the senders where the chat and the user's settings allow it. Otherwise
    /// tells only the user's own devices, so that the messages stop being unread on the phone.
    async fn tell(&self, chat: ConversationId, mut reads: Reads) {
        let app = &self.0.app;
        let privacy = app.privacy();
        if !privacy.settled {
            log::info!("read sync held: {} messages", reads.messages.len());
            self.0.held.borrow_mut().push((chat, reads));
            return;
        }
        let receipt = reads.accepted && privacy.send_read_receipts;
        let sync = reads.sync_anyway && app.can(Feature::ReadSync);
        if !receipt && !sync {
            let why = if reads.accepted {
                "receipts are off"
            } else {
                "not accepted"
            };
            log::info!(
                "read sync skipped: {why}, {} messages",
                reads.messages.len()
            );
            return;
        }
        // What failed here before goes along.
        let kept = self.0.failed.borrow_mut().shift_remove(&chat);
        if let Some(mut kept) = kept {
            kept.messages.retain(|m| !reads.messages.contains(m));
            kept.messages.append(&mut reads.messages);
            reads.messages = kept.messages;
            reads.sync_anyway |= kept.sync_anyway;
        }
        match app
            .backend
            .mark_read(&chat, &reads.messages, !receipt)
            .await
        {
            Ok(summary) => {
                report(reads.messages.len(), receipt, summary.as_ref());
                // The connection is up, so what failed in other chats goes now.
                self.send_failed_again();
            }
            Err(error) => {
                log::warn!("read receipt failed: {error}");
                // The cursor has moved, so nothing would ask for this read again.
                self.keep_failed(chat, reads);
            }
        }
    }

    fn keep_failed(&self, chat: ConversationId, mut reads: Reads) {
        let mut failed = self.0.failed.borrow_mut();
        reads.messages.sort_by_key(|m| m.sent_at);
        let excess = reads.messages.len().saturating_sub(FAILED_MESSAGES);
        reads.messages.drain(..excess);
        failed.shift_remove(&chat);
        failed.insert(chat, reads);
        if failed.len() > FAILED_CHATS {
            failed.shift_remove_index(0);
        }
    }

    /// Tells the user's devices that the reactions and votes on messages of ours were seen here, so
    /// that the phone drops what it announced. They are not messages: they never counted, and each
    /// target needs a sync of its own. They stay noted until it has gone out. A signal-cli that
    /// can't sync alone would send a real receipt, so there nothing goes.
    fn sync_activity(&self, chat: &ConversationId) -> Option<oneshot::Receiver<()>> {
        let app = &self.0.app;
        let me = app.self_id()?;
        let in_flight = &self.0.activity_in_flight;
        let seen: Vec<Millis> = {
            let (local, in_flight) = (app.stores.local.get(), in_flight.borrow());
            let fresh = |at: &Millis| !in_flight.contains(&(chat.clone(), *at));
            local
                .unread_activity(chat)
                .iter()
                .copied()
                .filter(fresh)
                .collect()
        };
        if seen.is_empty() {
            return None;
        }
        in_flight
            .borrow_mut()
            .extend(seen.iter().map(|at| (chat.clone(), *at)));
        let (this, chat) = (self.clone(), chat.clone());
        Some(self.in_order(async move {
            if this.tell_activity(&chat, &me, &seen).await {
                let local = &this.0.app.stores.local;
                local.update(|l| seen.iter().for_each(|at| l.drop_unread_activity(*at)));
            }
            let mut in_flight = this.0.activity_in_flight.borrow_mut();
            in_flight.retain(|(c, at)| *c != chat || !seen.contains(at));
        }))
    }

    /// Whether they need no further try.
    async fn tell_activity(&self, chat: &ConversationId, me: &ContactId, seen: &[Millis]) -> bool {
        let app = &self.0.app;
        if !app.can(Feature::ReadSync) {
            // It never can: the notes would only pile up.
            log::info!("read sync skipped: unsupported, {} messages", seen.len());
            return true;
        }
        let own = |at: &Millis| MessageRef {
            author: me.clone(),
            sent_at: *at,
        };
        let messages: Vec<_> = seen.iter().map(own).collect();
        match app.backend.mark_read(chat, &messages, true).await {
            Ok(summary) => {
                report(messages.len(), false, summary.as_ref());
                summary.is_none_or(|s| !matches!(s.sync, SyncOutcome::Failed(_)))
            }
            Err(error) => {
                log::warn!("read sync failed: {error}");
                false
            }
        }
    }
}

/// Counts and outcomes only. A read that clears here and stays unread on the phone must leave a
/// trace in the log, so anything but a success is a warning.
fn report(messages: usize, receipt: bool, summary: Option<&ReadSummary>) {
    let how = if receipt { "receipt" } else { "sync only" };
    let Some(summary) = summary else {
        log::info!("read sync sent: {messages} messages, {how}, outcome unreported");
        return;
    };
    let failed = matches!(summary.receipt, ReceiptOutcome::Failed(_))
        || matches!(summary.sync, SyncOutcome::Failed(_));
    let level = if failed {
        log::Level::Warn
    } else {
        log::Level::Info
    };
    log::log!(
        level,
        "read sync sent: {messages} messages, {how}, receipt {:?}, sync {:?}",
        summary.receipt,
        summary.sync
    );
    if let Some(partial) = &summary.failure {
        let (failed, of) = (partial.failed, partial.of);
        log::warn!(
            "read receipt failed for {failed} of {of}: {}",
            partial.first
        );
    }
}
