//! Which chats are listed.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use snowdrop_domain::color::color_for_id;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_domain::{ContactId, ConversationId, Message};

use super::App;
use crate::backend::Feature;
use crate::error::Result;
use crate::runtime::Task;

/// Work that runs once at a time. Asked for while it runs, it runs once more after.
#[derive(Default)]
struct Rounds {
    task: RefCell<Option<Task>>,
    again: Cell<bool>,
    running: Cell<bool>,
}

struct Inner {
    app: Rc<App>,
    /// Direct chats known to have a real message. One never stops being real.
    real: RefCell<HashSet<ConversationId>>,
    /// Which change last touched each chat, counted over all of them.
    changes: Cell<u64>,
    changed: RefCell<HashMap<ConversationId, u64>>,
    /// Chats whose archive was asked whether the user ever wrote there.
    asked: RefCell<HashSet<ConversationId>>,
    listing: Rounds,
    asking: Rounds,
}

/// Cheap to clone: the clones are the same service.
#[derive(Clone)]
pub struct Directory(Rc<Inner>);

impl fmt::Debug for Directory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Directory").finish_non_exhaustive()
    }
}

fn direct_peer(chat: &ConversationId) -> Option<ContactId> {
    match chat.parts() {
        Some((ConversationKind::Direct, peer)) => Some(peer.into()),
        _ => None,
    }
}

impl Directory {
    pub fn new(app: Rc<App>) -> Self {
        Self(Rc::new(Inner {
            app,
            real: RefCell::default(),
            changes: Cell::new(0),
            changed: RefCell::default(),
            asked: RefCell::default(),
            listing: Rounds::default(),
            asking: Rounds::default(),
        }))
    }

    /// Ends what runs in the background.
    pub fn stop(&self) {
        for rounds in [&self.0.listing, &self.0.asking] {
            rounds.task.take();
            rounds.running.set(false);
            rounds.again.set(false);
        }
    }

    /// Leaves out chats the user deleted: the backend can go on naming them. A message from the
    /// other side ends that.
    pub fn admit(&self, listed: Vec<Conversation>) -> Vec<Conversation> {
        let local = self.0.app.stores.local.get();
        let wanted = |c: &Conversation| !local.is_deleted(&c.id);
        listed.into_iter().filter(wanted).collect()
    }

    /// Once: chats this device already had when message requests came stay accepted.
    pub fn accept_known(&self, chats: &[ConversationId]) {
        let app = &self.0.app;
        if !app.stores.local.get().requests_seeded() {
            let now = app.runtime.now();
            app.stores.local.update(|l| l.grandfather(chats, now));
        }
    }

    /// A real message is stored in this chat.
    pub fn note_real(&self, chat: &ConversationId) {
        if !self.0.real.borrow().contains(chat) {
            self.0.real.borrow_mut().insert(chat.clone());
        }
    }

    /// Takes direct chats without a real message off the list; answers with them. signal-cli names
    /// people we never talked to.
    pub fn drop_stale(&self, seeded: &[(Conversation, bool)]) -> Vec<ConversationId> {
        for (chat, real) in seeded {
            if *real {
                self.note_real(&chat.id);
            }
        }
        let stale: Vec<_> = seeded
            .iter()
            .filter(|(chat, real)| !real && self.may_be_stale(chat))
            .map(|(chat, _)| chat.id.clone())
            .collect();
        self.take_off(&stale);
        log::info!("chats listed; {} without a message left out", stale.len());
        stale
    }

    fn take_off(&self, stale: &[ConversationId]) {
        if !stale.is_empty() {
            let conversations = &self.0.app.stores.conversations;
            conversations.update(|c| c.drop_placeholders(stale));
        }
    }

    /// Not a group, which the phone lists by membership; not a chat whose messages are still in the
    /// archive; and not one that is open, as one just started with someone is still empty.
    fn may_be_stale(&self, chat: &Conversation) -> bool {
        direct_peer(&chat.id).is_some()
            && !chat.history_has_messages
            && !chat.history_unreadable
            && !self.0.app.stores.ui.get().is_open_anywhere(&chat.id)
    }

    /// The backend says a chat changed. That alone does not list a person without a real message:
    /// they appear with that message.
    pub fn changed(&self, chat: Conversation) {
        let stores = &self.0.app.stores;
        let unknown = direct_peer(&chat.id).is_some()
            && stores.conversations.get().get(&chat.id).is_none()
            && !self.0.real.borrow().contains(&chat.id);
        if unknown || stores.local.get().is_deleted(&chat.id) {
            return;
        }
        let change = self.0.changes.get() + 1;
        self.0.changes.set(change);
        self.0.changed.borrow_mut().insert(chat.id.clone(), change);
        stores.conversations.update(|c| c.upsert(chat));
    }

    /// A real message came in a chat that is not listed. One with a person can be shown at once; a
    /// group needs what the backend knows of it.
    pub fn found_by(&self, message: &Message) {
        let app = &self.0.app;
        if let (Some(peer), Some(me)) = (direct_peer(&message.conversation_id), app.self_id()) {
            let known = app.stores.contacts.get().get(&peer).map(|c| c.name.clone());
            let title = known.clone().unwrap_or_else(|| peer.to_string());
            if known.is_none() {
                let stranger = Contact {
                    id: peer.clone(),
                    name: title.clone(),
                    color: color_for_id(peer.as_str()),
                    ..Contact::default()
                };
                app.stores.contacts.update(|c| c.upsert(stranger));
            }
            let chat = Conversation {
                last_activity_at: message.sent_at,
                ..Conversation::direct(&me, &peer, title)
            };
            app.stores.conversations.update(|c| c.upsert(chat));
        }
        self.refresh();
    }

    /// Lists the chats again in the background. Asked for while that runs, it is done once more.
    pub fn refresh(&self) {
        self.start(
            |d| &d.listing,
            |this| Box::pin(async move { this.list().await }),
        );
    }

    async fn list(&self) -> Result<()> {
        let app = &self.0.app;
        let asked_at = self.0.changes.get();
        let mut listed = self.admit(app.backend.conversations().await?);
        let fresh: Vec<_> = {
            // A chat that changed after the question is newer than the answer.
            let changed = self.0.changed.borrow();
            let still = |c: &&Conversation| changed.get(&c.id).is_none_or(|at| *at <= asked_at);
            listed.iter().filter(still).cloned().collect()
        };
        app.stores.conversations.update(|c| c.upsert_many(fresh));
        // Each listing names the stale ones again.
        listed.retain(|c| self.may_be_stale(c) && !self.0.real.borrow().contains(&c.id));
        let chats: Vec<_> = listed.into_iter().map(|c| c.id).collect();
        let mut checked = app
            .archive
            .run(move |h| {
                let mut checked = Vec::with_capacity(chats.len());
                for chat in chats {
                    let real = h.latest_real(&chat)?.is_some();
                    checked.push((chat, real));
                }
                Ok(checked)
            })
            .await?;
        for (chat, _) in checked.iter().filter(|(_, real)| *real) {
            self.note_real(chat);
        }
        // Asked again, as a message may have come while the history was searched.
        checked.retain(|(chat, _)| !self.0.real.borrow().contains(chat));
        let stale: Vec<_> = checked.into_iter().map(|(chat, _)| chat).collect();
        self.take_off(&stale);
        self.ask_archive();
        Ok(())
    }

    /// A chat the user started on their phone is accepted, but for one with nothing stored here
    /// only the archive knows that. Asking is slow, so it happens in the background, a chat at a
    /// time, and only for those that look like requests. The answer only ever accepts; a question
    /// that failed is asked again after the next listing.
    pub fn ask_archive(&self) {
        if self.0.app.can(Feature::HistoryArchive) {
            self.start(
                |d| &d.asking,
                |this| Box::pin(async move { this.ask().await }),
            );
        }
    }

    async fn ask(&self) -> Result<()> {
        let app = &self.0.app;
        let chats: Vec<ConversationId> = {
            let (conversations, asked) = (app.stores.conversations.get(), self.0.asked.borrow());
            let open = |c: &&Rc<Conversation>| c.history_has_messages && !asked.contains(&c.id);
            conversations
                .all()
                .filter(open)
                .map(|c| c.id.clone())
                .collect()
        };
        for chat in chats {
            if app.request_state(&chat) != MessageRequestState::Request {
                continue;
            }
            match app.backend.archive_has_outgoing(&chat).await {
                Ok(wrote) => {
                    self.0.asked.borrow_mut().insert(chat.clone());
                    if wrote {
                        let now = app.runtime.now();
                        app.stores.local.update(|l| l.mark_accepted(&chat, now));
                    }
                }
                Err(error) => log::error!("asking the archive about a chat failed: {error}"),
            }
        }
        Ok(())
    }

    fn start(
        &self,
        rounds: fn(&Inner) -> &Rounds,
        work: fn(Self) -> futures_util::future::LocalBoxFuture<'static, Result<()>>,
    ) {
        let state = rounds(&self.0);
        if state.running.replace(true) {
            state.again.set(true);
            return;
        }
        let this = self.clone();
        let task = self.0.app.runtime.spawn(async move {
            let state = rounds(&this.0);
            loop {
                state.again.set(false);
                if let Err(error) = work(this.clone()).await {
                    log::error!("listing the chats failed: {error}");
                }
                if !state.again.get() {
                    break;
                }
            }
            state.running.set(false);
        });
        state.task.replace(Some(task));
    }
}
