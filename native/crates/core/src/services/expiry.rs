//! Disappearing messages: removing them when their time is up, and starting the countdowns of
//! those imported from the phone's archive.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexSet;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_history::History;

use super::{App, previews};
use crate::backend::{ArchiveRef, ArchiveState, Feature};
use crate::error::{Error, ErrorKind, Result};
use crate::runtime::Timer;

/// How often to look for what is due, whatever is known of the next one: a delete that failed gets
/// its next try then.
const BEAT: Duration = Duration::from_secs(30);

/// How many messages are handled at a time.
const BATCH: usize = 500;

/// Purged messages remembered, so that the server delivering one again does not bring it back. Not
/// needed after a restart: such a message is past its time as it arrives.
const REMEMBERED: usize = 2_000;

/// What the service needs from those around it.
pub trait ExpiryHost {
    /// Runs a purge behind the events that already wait.
    fn queue(&self, purge: LocalBoxFuture<'static, Result<()>>);
    /// These are about to go for good: the archive must not bring them back.
    fn expired(&self, messages: &[MessageId]);
    /// These are gone, and so is whatever was said about them.
    fn removed(&self, messages: &[Message]);
}

struct Inner {
    app: Rc<App>,
    host: Box<dyn ExpiryHost>,
    running: Cell<bool>,
    next: RefCell<Option<(Millis, Timer)>>,
    purged: RefCell<IndexSet<MessageId>>,
    /// Imported messages whose countdown is being asked for.
    starting: RefCell<HashSet<MessageId>>,
}

/// Cheap to clone: the clones are the same service.
#[derive(Clone)]
pub struct Expiry(Rc<Inner>);

impl fmt::Debug for Expiry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Expiry").finish_non_exhaustive()
    }
}

enum Settled {
    Gone(Message),
    Counting(Message),
}

impl Expiry {
    pub fn new(app: Rc<App>, host: impl ExpiryHost + 'static) -> Self {
        Self(Rc::new(Inner {
            app,
            host: Box::new(host),
            running: Cell::new(false),
            next: RefCell::default(),
            purged: RefCell::default(),
            starting: RefCell::default(),
        }))
    }

    /// Purges what is due now, and from then on whatever becomes due.
    pub fn start(&self) {
        self.0.running.set(true);
        self.note_expiry(self.0.app.runtime.now());
    }

    pub fn stop(&self) {
        self.0.running.set(false);
        self.0.next.take();
    }

    /// A message expires at `at`: it goes then, not at a later beat.
    pub fn note_expiry(&self, at: Millis) {
        let this = &self.0;
        let sooner = this
            .next
            .borrow()
            .as_ref()
            .is_none_or(|(next, _)| at < *next);
        if !this.running.get() || !sooner {
            return;
        }
        let wait = u64::try_from(at - this.app.runtime.now()).unwrap_or(0);
        let weak = Rc::downgrade(this);
        let timer = this
            .app
            .runtime
            .after(Duration::from_millis(wait), move || {
                if let Some(this) = weak.upgrade() {
                    Self(this).beat();
                }
            });
        this.next.replace(Some((at, timer)));
    }

    fn beat(&self) {
        let this = &self.0;
        this.next.take();
        this.host.queue(Box::pin(self.clone().purge_due()));
        self.wait_a_beat();
    }

    fn wait_a_beat(&self) {
        let beat = Millis::try_from(BEAT.as_millis()).unwrap_or(Millis::MAX);
        self.note_expiry(self.0.app.runtime.now() + beat);
    }

    async fn purge_due(self) -> Result<()> {
        self.purge().await?;
        let next = self.0.app.archive.run(History::next_expiry).await?;
        // One that is past and still there could not be deleted: it is left to the beat.
        if let Some(next) = next.filter(|next| *next > self.0.app.runtime.now()) {
            self.note_expiry(next);
        }
        Ok(())
    }

    /// Removes every message whose time is up. One that can't be deleted does not keep the others.
    pub async fn purge(&self) -> Result<()> {
        let app = &self.0.app;
        loop {
            let now = app.runtime.now();
            let due = app.archive.run(move |h| h.expired(now, BATCH)).await?;
            let found = due.len();
            // Remembered first: they are due either way, and once deleted nothing here may be
            // left undone by a stop.
            let ids: Vec<_> = due.iter().map(|m| m.id.clone()).collect();
            self.0.host.expired(&ids);
            let (gone, failure) = app
                .archive
                .run(move |h| {
                    let mut gone = Vec::with_capacity(due.len());
                    let mut failure: Option<Error> = None;
                    for message in due {
                        match h.delete(&message.id) {
                            Ok(()) => gone.push(message),
                            Err(error) => failure = Some(error.into()),
                        }
                    }
                    Ok((gone, failure))
                })
                .await?;
            self.take_out(&gone).await?;
            if let Some(error) = failure {
                log::error!("purging an expired message failed: {error}");
                return Ok(());
            }
            if found < BATCH {
                return Ok(());
            }
        }
    }

    async fn take_out(&self, gone: &[Message]) -> Result<()> {
        for message in gone {
            self.remember(message.id.clone());
        }
        let shown = previews::take_out(&self.0.app, gone).await;
        self.0.host.removed(gone);
        shown
    }

    /// Whether a message was purged, so that nothing may bring it back.
    pub fn was_purged(&self, id: &MessageId) -> bool {
        self.0.purged.borrow().contains(id)
    }

    pub fn remember(&self, purged: MessageId) {
        let mut all = self.0.purged.borrow_mut();
        all.insert(purged);
        if all.len() > REMEMBERED {
            all.shift_remove_index(0);
        }
    }

    /// Asks the archive about imported messages whose countdown it may have started without us
    /// hearing of it, as the app was closed at that moment.
    pub async fn recover_countdowns(&self) -> Result<()> {
        let app = &self.0.app;
        if !app.can(Feature::HistoryArchive) {
            return Ok(());
        }
        let pending = app.archive.run(History::pending_history_timers).await?;
        if pending.is_empty() {
            return Ok(());
        }
        let archive = app.backend.archive_id().await?;
        let (pending, left): (Vec<_>, Vec<_>) = pending
            .into_iter()
            .partition(|m| is_from(archive.as_deref(), m));
        self.count_from_now(&left).await?;
        for batch in pending.chunks(BATCH) {
            let asked = cursors(batch);
            let states = app.backend.archive_state(&refs(&asked)).await?;
            let answered: HashSet<_> = states.iter().map(|s| &s.id).collect();
            if states.len() != batch.len() || !batch.iter().all(|m| answered.contains(&m.id)) {
                return Err(bad_answer("the archive left out or repeated a message"));
            }
            self.settle(asked, states).await?;
        }
        Ok(())
    }

    /// The archive these came from is not there any more: this computer was linked again, or they
    /// were brought over from another app. Nobody will say when they are read, so their countdowns
    /// start now, and they never stay for good.
    async fn count_from_now(&self, left: &[Message]) -> Result<()> {
        let now = self.0.app.runtime.now();
        for batch in left.chunks(BATCH) {
            let states = batch.iter().map(|message| ArchiveState {
                id: message.id.clone(),
                expires_at: message
                    .expires_after_read_ms
                    .map(|ms| now.saturating_add(ms.max(1))),
                unavailable: false,
            });
            self.settle(cursors(batch), states.collect()).await?;
        }
        Ok(())
    }

    /// Imported messages came into view: starts the countdowns that waited for that.
    pub async fn seen(&self, chat: &ConversationId, ids: &[MessageId]) -> Result<()> {
        let app = &self.0.app;
        if !app.can(Feature::HistoryArchive) {
            return Ok(());
        }
        let claimed: Vec<_> = {
            let mut starting = self.0.starting.borrow_mut();
            let fresh = |id: &&MessageId| starting.insert((*id).clone());
            ids.iter().filter(fresh).cloned().collect()
        };
        if claimed.is_empty() {
            return Ok(());
        }
        let _claim = Claim(&self.0.starting, &claimed);
        let (chat, ids) = (chat.clone(), claimed.clone());
        let waiting = app
            .archive
            .run(move |h| {
                let mut waiting = Vec::new();
                for id in &ids {
                    waiting.extend(h.get(id)?.filter(|m| {
                        m.conversation_id == chat
                            && m.expires_after_read_ms.is_some_and(|ms| ms != 0)
                            && m.expires_at.is_none()
                            && !m.deleted
                    }));
                }
                Ok(waiting)
            })
            .await?;
        let asked = cursors(&waiting);
        if asked.is_empty() {
            return Ok(());
        }
        let states = app.backend.mark_archive_read(&refs(&asked)).await?;
        let started = states
            .iter()
            .all(|s| s.unavailable || s.expires_at.is_some());
        self.settle(asked, states).await?;
        if started {
            Ok(())
        } else {
            Err(bad_answer("the archive started no countdown"))
        }
    }

    /// Takes the archive's deadlines over for messages that still are the ones asked about.
    async fn settle(
        &self,
        asked: HashMap<MessageId, String>,
        states: Vec<ArchiveState>,
    ) -> Result<()> {
        if states
            .iter()
            .any(|s| s.expires_at.is_some_and(|at| at <= 0))
        {
            return Err(bad_answer("the archive gave an impossible deadline"));
        }
        let app = &self.0.app;
        let now = app.runtime.now();
        let settled = app
            .archive
            .run(move |h| {
                let mut settled = Vec::new();
                for ArchiveState {
                    id,
                    expires_at,
                    unavailable,
                } in states
                {
                    let Some(cursor) = asked.get(&id) else {
                        continue;
                    };
                    let Some(held) = h.get(&id)? else { continue };
                    if held.history_cursor.as_ref() != Some(cursor) {
                        continue;
                    }
                    if unavailable || expires_at.is_some_and(|at| at <= now) {
                        h.delete(&id)?;
                        settled.push(Settled::Gone(held));
                    } else if let Some(at) = expires_at {
                        let counting = h.update(&id, |mut m| {
                            m.expires_at = Some(m.expires_at.map_or(at, |held| held.min(at)));
                            m.expires_after_read_ms = None;
                            m
                        })?;
                        settled.extend(counting.map(Settled::Counting));
                    }
                }
                Ok(settled)
            })
            .await?;
        let mut gone = Vec::new();
        for message in settled {
            match message {
                Settled::Gone(message) => gone.push(message),
                Settled::Counting(message) => {
                    message
                        .expires_at
                        .into_iter()
                        .for_each(|at| self.note_expiry(at));
                    let (chat, id) = (message.conversation_id.clone(), message.id.clone());
                    let messages = &app.stores.messages;
                    messages.update(|m| m.update(&chat, &id, |held| *held = message));
                }
            }
        }
        self.take_out(&gone).await
    }
}

/// Holds messages as being asked about.
struct Claim<'a>(&'a RefCell<HashSet<MessageId>>, &'a [MessageId]);

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        let mut starting = self.0.borrow_mut();
        for id in self.1 {
            starting.remove(id);
        }
    }
}

/// Whether this archive is the one the message came from.
fn is_from(archive: Option<&str>, message: &Message) -> bool {
    let cursor = message.history_cursor.as_deref();
    let rest = archive.and_then(|archive| cursor?.strip_prefix(archive));
    rest.is_some_and(|rest| rest.starts_with(':'))
}

fn cursors(messages: &[Message]) -> HashMap<MessageId, String> {
    let cursor = |m: &Message| Some((m.id.clone(), m.history_cursor.clone()?));
    messages.iter().filter_map(cursor).collect()
}

fn refs(asked: &HashMap<MessageId, String>) -> Vec<ArchiveRef> {
    let name = |(id, cursor): (&MessageId, &String)| ArchiveRef {
        id: id.clone(),
        cursor: cursor.clone(),
    };
    asked.iter().map(name).collect()
}

fn bad_answer(what: &str) -> Error {
    Error::new(ErrorKind::InvalidResponse, what)
}
