//! Listing contacts and groups: one request in flight, shared by all who ask.

use std::rc::Rc;
use std::time::Duration;

use futures_channel::oneshot;
use snowdrop_core::Result;
use snowdrop_core::backend::Event;
use snowdrop_domain::avatar::AvatarRef;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId};

use crate::directory::{CONTACTS_TIMEOUT_MS, Listing, REFRESH_DEBOUNCE_MS};
use crate::params::Params;
use crate::rpc::{Call, invalid_response};
use crate::session::{Session, gone};
use crate::wire;

/// How long a chat or contact list waits for the contact listing before it goes without names.
const CONTACTS_WAIT_MS: Millis = 5_000;

type Waiting = Vec<oneshot::Sender<Result<()>>>;

/// A listing under way.
#[derive(Default)]
pub(crate) struct Slot {
    waiting: Waiting,
    /// Who needs one that starts after they asked: a single follow-up for all of them.
    follow: Waiting,
    /// Until when the lists wait for this one.
    deadline: Option<Millis>,
}

#[derive(Clone, Copy)]
enum Which {
    Contacts,
    Groups,
}

impl Session {
    fn slot(&self, which: Which) -> &std::cell::RefCell<Option<Slot>> {
        match which {
            Which::Contacts => &self.contacts_slot,
            Which::Groups => &self.groups_slot,
        }
    }

    /// Shares the listing under way, or starts one. `force` means newer data than what was there
    /// when the caller asked, which one that already runs may not be.
    fn join(self: &Rc<Self>, which: Which, force: bool) -> oneshot::Receiver<Result<()>> {
        let (tell, answer) = oneshot::channel();
        // Nothing lists for a closed connection: who asks hears that at once.
        if self.running.borrow().is_none() {
            return answer;
        }
        let start = {
            let mut slot = self.slot(which).borrow_mut();
            let start = slot.is_none();
            let slot = slot.get_or_insert_default();
            if force && !start {
                slot.follow.push(tell);
            } else {
                slot.waiting.push(tell);
            }
            start
        };
        if start {
            let session = Rc::clone(self);
            self.behind(async move { session.list(which).await });
        }
        answer
    }

    async fn list(self: Rc<Self>, which: Which) {
        loop {
            let result = match which {
                Which::Contacts => self.list_contacts().await,
                Which::Groups => self.list_groups().await,
            };
            let (waiting, again) = {
                let mut slot = self.slot(which).borrow_mut();
                let Some(state) = slot.as_mut() else { return };
                let waiting = std::mem::take(&mut state.waiting);
                state.waiting = std::mem::take(&mut state.follow);
                state.deadline = None;
                let again = !state.waiting.is_empty();
                if !again {
                    *slot = None;
                }
                (waiting, again)
            };
            for one in waiting {
                // It may have given up.
                let _ = one.send(result.clone());
            }
            if !again {
                return;
            }
        }
    }

    /// Never fails: the cache stays as it was and the next call tries again.
    pub async fn load_contacts(self: &Rc<Self>, force: bool) {
        if force || !self.directory.borrow().contacts_fresh(self.now()) {
            // A failure was logged where it happened.
            let _ = self.join(Which::Contacts, force).await;
        }
    }

    pub fn load_contacts_behind(self: &Rc<Self>, force: bool) {
        if force || !self.directory.borrow().contacts_fresh(self.now()) {
            drop(self.join(Which::Contacts, force));
        }
    }

    /// The contacts, as far as they come within five seconds of being listed.
    pub async fn contacts_soon(self: &Rc<Self>) {
        if self.directory.borrow().contacts_fresh(self.now()) {
            return;
        }
        let answer = self.join(Which::Contacts, false);
        let now = self.now();
        let deadline = self
            .contacts_slot
            .borrow_mut()
            .as_mut()
            .map(|slot| *slot.deadline.get_or_insert(now + CONTACTS_WAIT_MS));
        let left = deadline.map_or(0, |at| u64::try_from(at - now).unwrap_or(0));
        // Without them the list still shows.
        let _ = self
            .env
            .runtime
            .timeout(Duration::from_millis(left), answer)
            .await;
    }

    pub async fn load_groups(self: &Rc<Self>, force: bool) -> Result<()> {
        if !force && self.directory.borrow().groups_fresh(self.now()) {
            return Ok(());
        }
        self.join(Which::Groups, force)
            .await
            .unwrap_or_else(|_| Err(gone()))
    }

    async fn rows(&self, what: Call<'_>) -> Result<serde_json::Value> {
        let method = what.method;
        let reply = self.call(what).await?;
        if reply.is_array() {
            Ok(reply)
        } else {
            Err(invalid_response(method, false))
        }
    }

    fn begin_listing(&self) -> Listing {
        let now = self.now();
        self.directory.borrow_mut().begin_listing(now)
    }

    async fn list_contacts(self: &Rc<Self>) -> Result<()> {
        let listing = self.begin_listing();
        let mut params = Params::new();
        params.insert("allRecipients".to_owned(), true.into());
        let call = Call::new("listContacts", params).within(CONTACTS_TIMEOUT_MS / 1000);
        let rows = match self.rows(call).await {
            Ok(rows) => wire::contacts(&rows),
            Err(error) => {
                log::debug!("listContacts failed; keeping the cached contacts: {error}");
                self.directory.borrow_mut().contacts_failed(listing);
                return Err(error);
            }
        };
        let changes = self.directory.borrow_mut().apply_contacts(
            listing,
            &rows,
            &mut self.identity.borrow_mut(),
            Some(&mut self.peers.borrow_mut()),
        );
        self.save_peers();
        for id in changes.new_pictures {
            self.files.forget_avatar(&AvatarRef::Contact(id));
        }
        for contact in changes.changed {
            let id = contact.id.clone();
            self.emit(&Event::ContactUpdated(Box::new(contact)));
            self.emit_direct(&id);
        }
        Ok(())
    }

    /// Tells that a listed direct chat may look different.
    fn emit_direct(&self, peer: &ContactId) {
        if self.peers.borrow().has(peer.as_str()) {
            let conversation = self.direct_conversation(peer.as_str(), 0);
            self.emit(&Event::ConversationUpdated(Box::new(conversation)));
        }
    }

    async fn list_groups(&self) -> Result<()> {
        let listing = self.begin_listing();
        let rows = self.rows(Call::new("listGroups", Params::new())).await?;
        let changed = self.directory.borrow_mut().apply_groups(
            listing,
            &wire::groups(&rows),
            &mut self.identity.borrow_mut(),
            Some(&mut self.peers.borrow_mut()),
        );
        self.save_peers();
        for group in changed {
            self.emit(&Event::ConversationUpdated(Box::new(group)));
        }
        Ok(())
    }

    /// One group as it is now; `None` for one that is not ours to show.
    pub async fn fetch_group(&self, group_id: &str) -> Result<Option<Conversation>> {
        let listing = self.begin_listing();
        let mut params = Params::new();
        params.insert("groupId".to_owned(), serde_json::json!([group_id]));
        let rows = self.rows(Call::new("listGroups", params)).await?;
        let Some(row) = wire::groups(&rows).into_iter().next() else {
            return Ok(None);
        };
        let fetched = self.directory.borrow_mut().apply_group(
            listing,
            &row,
            &mut self.identity.borrow_mut(),
            Some(&mut self.peers.borrow_mut()),
        );
        self.save_peers();
        if let Some(left) = &fetched.left_to_store {
            self.save_left(left);
        }
        self.files
            .forget_avatar(&AvatarRef::Group(ConversationId::group(&row.id)));
        Ok(fetched.conversation)
    }

    /// Lists the contacts again soon, after whatever else asks for it.
    pub fn schedule_contacts_refresh(self: &Rc<Self>, reason: Option<&str>) {
        let now = self.now();
        if !self.directory.borrow_mut().wants_refresh(reason, now) {
            return;
        }
        let mut running = self.running.borrow_mut();
        let Some(running) = running.as_mut() else {
            return;
        };
        if running
            .refresh
            .as_ref()
            .is_some_and(snowdrop_core::runtime::Timer::is_pending)
        {
            return;
        }
        let session = Rc::downgrade(self);
        let delay = Duration::from_millis(REFRESH_DEBOUNCE_MS);
        running.refresh = Some(self.env.runtime.after(delay, move || {
            if let Some(session) = session.upgrade() {
                session.load_contacts_behind(true);
            }
        }));
    }
}
