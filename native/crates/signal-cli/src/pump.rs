//! The events of the stream, decoded on arrival and passed on in their order.
//!
//! # Ordering contract
//!
//! One queue applies the decoded events strictly in arrival order. The checkpoint of a stream
//! position is emitted after every event of that position, and `CaughtUp` only after everything
//! that arrived before it.
//!
//! Outside the queue, on purpose: `CatchingUp` (it must run before the backlog it announces), the
//! status, `PhonePrivacyChanged`, `Backfill`, `ContactUpdated` (a later refresh replaces them),
//! and anything that waits on the network: the contact listing, which may take minutes. An event
//! is applied inside the queue only when order is the point: a group update waits there for a
//! local `listGroups`, so that its line lands between the messages around it.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use serde_json::Value;
use snowdrop_core::Result;
use snowdrop_core::backend::{Event, MessageRef};
use snowdrop_core::stores::session::BackfillStatus;
use snowdrop_domain::ConversationKind;
use snowdrop_domain::conversation::{Conversation, GroupPermission};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::text::strip_bidi_controls;
use snowdrop_domain::{ContactId, ConversationId};

use crate::normalise::{AdapterEvent, Context, normalise_receive, system_line};
use crate::session::Session;
use crate::transport::TransportEvent;
use snowdrop_domain::group_lines::describe_group_change;

/// The notification's parameters; a transport may hand them over as text.
fn payload(data: Value) -> Option<Value> {
    match data {
        Value::String(text) => crate::parse_json(&text),
        value => Some(value),
    }
}

fn backfill(data: Value) -> Option<Event> {
    let payload = payload(data)?;
    let author = payload.get("targetAuthor")?.as_str()?;
    let sent_at: Millis = match payload.get("targetTimestamp")? {
        Value::Number(n) => n.as_i64()?,
        Value::String(text) => text.parse().ok()?,
        _ => return None,
    };
    let status = match payload.get("status")?.as_str()? {
        "pending" => BackfillStatus::Pending,
        "ready" => BackfillStatus::Ready,
        "failed" => BackfillStatus::Failed,
        _ => return None,
    };
    let ids = payload.get("attachmentIds")?.as_array()?;
    Some(Event::Backfill {
        target: MessageRef {
            author: ContactId::from(author),
            sent_at,
        },
        status,
        ids: ids
            .iter()
            .map(|id| id.as_str().map(str::to_owned))
            .collect::<Option<_>>()?,
    })
}

/// Every `<prefix>Uuid` beside a `<prefix>Number` names one person, wherever it sits.
fn learn_pairs(value: &Value, learn: &mut dyn FnMut(&str, &str)) {
    match value {
        Value::Object(object) => {
            for (key, uuid) in object {
                let Some(prefix) = key.strip_suffix("Uuid") else {
                    continue;
                };
                let number = object.get(&format!("{prefix}Number"));
                if let (Some(uuid), Some(number)) = (uuid.as_str(), number.and_then(Value::as_str))
                {
                    learn(uuid, number);
                }
            }
            object.values().for_each(|v| learn_pairs(v, learn));
        }
        Value::Array(items) => items.iter().for_each(|v| learn_pairs(v, learn)),
        _ => {}
    }
}

impl Session {
    pub fn on_event(self: &Rc<Self>, event: TransportEvent) {
        let TransportEvent { kind, data, cursor } = event;
        let mut events = Vec::new();
        match kind.as_str() {
            "receiveCatchingUp" => {
                let number = self.env.catch_up.get() + 1;
                self.env.catch_up.set(number);
                self.emit(&Event::CatchingUp(Some(number)));
            }
            // Queued like a message: not before what arrived ahead of it is applied.
            "receiveCaughtUp" => events.push(AdapterEvent::Event(Event::CaughtUp(Some(
                self.env.catch_up.get(),
            )))),
            "receiveConfigurationChanged" => self.emit(&Event::PhonePrivacyChanged),
            "attachmentBackfill" => match backfill(data) {
                Some(event) => self.emit(&event),
                None => log::debug!("ignored a malformed attachmentBackfill event"),
            },
            "receive" => match payload(data) {
                Some(payload) => events = self.read(&payload),
                // Never the data: it can hold message text.
                None => log::debug!("ignored an event that is not JSON"),
            },
            _ => log::debug!("ignored an event of another kind"),
        }
        // Even an ignored event moves the resume position.
        self.enqueue(events, cursor);
    }

    fn read(&self, payload: &Value) -> Vec<AdapterEvent> {
        {
            let mut identity = self.identity.borrow_mut();
            let text = |from: &Value, key: &str| from.get(key)?.as_str().map(str::to_owned);
            // The daemon labels every event with the account it belongs to.
            if let Some(account) = text(payload, "account") {
                identity.add(&account);
            }
            if let Some(envelope) = payload.get("envelope") {
                let uuid = text(envelope, "sourceUuid");
                let number = text(envelope, "sourceNumber");
                identity.learn_pair(uuid.as_deref(), number.as_deref());
            }
            let mut peers = self.peers.borrow_mut();
            learn_pairs(payload, &mut |uuid, number| {
                peers.learn_pair(Some(uuid), Some(number));
            });
        }
        self.save_peers();
        let identity = self.identity.borrow();
        let peers = self.peers.borrow();
        let directory = self.directory.borrow();
        normalise_receive(
            payload,
            &Context {
                identity: &identity,
                resolve_peer: &|id| peers.resolve(id).to_owned(),
                name_of: &|id| {
                    let contact = directory.contact(&ContactId::from(id))?;
                    Some(contact.name.clone())
                },
                now: self.now(),
                skipped: &|why| log::debug!("skipped part of an event: {why}"),
            },
        )
    }

    fn enqueue(self: &Rc<Self>, events: Vec<AdapterEvent>, cursor: String) {
        // The group as it is *now*: a listing before the update is handled would already hold
        // the new state.
        for event in &events {
            if let AdapterEvent::GroupChanged { chat, actor, .. } = event {
                let directory = self.directory.borrow();
                self.group_changes
                    .borrow_mut()
                    .arrived(chat, directory.group(chat), actor);
            }
        }
        let running = self.running.borrow();
        let Some(running) = running.as_ref() else {
            return;
        };
        self.batches.set(self.batches.get() + 1);
        let session = Rc::downgrade(self);
        running.queue.push("applying an event", async move {
            let Some(session) = Weak::upgrade(&session) else {
                return Ok(());
            };
            let _batch = Batch(&session.batches);
            for event in events {
                session.apply(event).await;
            }
            if !cursor.is_empty() {
                session.emit(&Event::Checkpoint(cursor));
            }
            Ok(())
        });
    }

    async fn apply(self: &Rc<Self>, event: AdapterEvent) {
        match event {
            AdapterEvent::Event(event) => self.pass_on(event).await,
            AdapterEvent::ExpirationChanged { chat, seconds } => self.apply_timer(&chat, seconds),
            AdapterEvent::GroupChanged {
                group_id,
                chat,
                actor,
                sent_at,
            } => {
                self.apply_group_change(&group_id, &chat, &actor, sent_at)
                    .await;
            }
            AdapterEvent::ContactsChanged => {
                // The contact listing can take minutes, so it never holds the queue. The group
                // one is local and stays in order, for a later update's comparison.
                self.load_contacts_behind(true);
                if let Err(error) = self.load_groups_again().await {
                    log::warn!("listing the groups after a sync failed: {error}");
                }
            }
            // A sync with no type is the phone's "fetch your profile again": only debounced.
            AdapterEvent::DirectoryHint { sync_type } => {
                let reason = sync_type.map(|kind| format!("sync:{kind}"));
                self.schedule_contacts_refresh(reason.as_deref());
            }
        }
    }

    async fn pass_on(self: &Rc<Self>, event: Event) {
        match &event {
            Event::Message { message, .. } => {
                self.note_unknown(&message.conversation_id, &message.author_id);
                // Only a real message lists a chat or raises it.
                if message.kind == MessageKind::Normal {
                    self.note_peer(&message.conversation_id, message.sent_at);
                }
            }
            Event::Deleted {
                chat,
                by_admin: Some(admin),
                ..
            } => {
                if !self.allowed(chat, admin, |_| true).await {
                    return;
                }
            }
            Event::Pinned { chat, by, .. } => {
                // Any member may pin, unless only admins may edit the group.
                let restricted = |group: &Conversation| {
                    group
                        .permissions
                        .as_ref()
                        .is_some_and(|p| p.edit_details == GroupPermission::OnlyAdmins)
                };
                if !self.allowed(chat, by, restricted).await {
                    return;
                }
            }
            _ => {}
        }
        self.emit(&event);
    }

    fn note_unknown(self: &Rc<Self>, chat: &ConversationId, author: &ContactId) {
        if !self.is_self(author.as_str()) && self.directory.borrow().contact(author).is_none() {
            self.schedule_contacts_refresh(Some(&format!("author:{author}")));
        }
        if matches!(chat.parts(), Some((ConversationKind::Group, _))) {
            let mut directory = self.directory.borrow_mut();
            if directory.group(chat).is_none() {
                directory.invalidate_groups();
            }
        }
    }

    /// Lists a direct chat, or raises it, ahead of its message.
    pub fn note_peer(&self, chat: &ConversationId, at: Millis) {
        let Some((ConversationKind::Direct, peer)) = chat.parts() else {
            return;
        };
        let newer = self.peers.borrow_mut().touch(peer, at);
        if newer {
            self.save_peers();
            let conversation = self.direct_conversation(peer, at);
            self.emit(&Event::ConversationUpdated(Box::new(conversation)));
        }
    }

    pub fn apply_timer(&self, chat: &ConversationId, seconds: u32) {
        let Some((kind, target)) = chat.parts() else {
            return;
        };
        let conversation = if kind == ConversationKind::Direct {
            self.directory
                .borrow_mut()
                .set_dm_timer(&ContactId::from(target), seconds);
            let known = self.peers.borrow().has(target);
            known.then(|| self.direct_conversation(target, 0))
        } else {
            let group = self.directory.borrow().group(chat).cloned();
            group.map(|mut group| {
                group.expire_timer_sec = seconds;
                self.directory.borrow_mut().set_group(group.clone());
                group
            })
        };
        if let Some(conversation) = conversation {
            self.emit(&Event::ConversationUpdated(Box::new(conversation)));
        }
    }

    /// Whether `sender` may do what takes an admin when `needs_admin` says so: signal-cli passes
    /// such actions on from anyone. A "no" from the cached group is asked again, as they may have
    /// been promoted since. When nobody can say who the admins are the answer is yes: this is a
    /// second line, and refusing would leave up what a real moderator removed.
    async fn allowed(
        &self,
        chat: &ConversationId,
        sender: &ContactId,
        needs_admin: impl Fn(&Conversation) -> bool,
    ) -> bool {
        let Some((ConversationKind::Group, group_id)) = chat.parts() else {
            return true;
        };
        // Our own linked devices are trusted.
        if sender.as_str() == self.self_id() {
            return true;
        }
        let judge = |group: Option<&Conversation>| {
            group
                .filter(|g| !g.admin_ids.is_empty())
                .map(|g| !needs_admin(g) || g.admin_ids.contains(sender))
        };
        let cached = judge(self.directory.borrow().group(chat));
        if cached == Some(true) {
            return true;
        }
        let listed = self.fetch_group_again(group_id).await.ok().flatten();
        judge(listed.as_ref()).or(cached).unwrap_or(true)
    }

    async fn apply_group_change(
        &self,
        group_id: &str,
        chat: &ConversationId,
        actor: &ContactId,
        sent_at: Millis,
    ) {
        let turn = self.group_changes.borrow_mut().take(chat);
        if !turn.last {
            return;
        }
        let system = |author: &ContactId, text: String| {
            self.emit_line(chat, author.as_str(), sent_at, text, "group");
        };
        let after = match self.fetch_group_again(group_id).await {
            Ok(Some(after)) => after,
            Ok(None) => return,
            Err(error) => {
                log::warn!("listing a changed group failed: {error}");
                system(actor, "The group was updated.".to_owned());
                return;
            }
        };
        self.emit(&Event::ConversationUpdated(Box::new(after.clone())));
        if after.left && turn.before.as_ref().is_some_and(|b| !b.left) {
            system(
                actor,
                "You are no longer a member of this group.".to_owned(),
            );
            return;
        }
        let actor_name = turn.actor.as_ref().map(|a| self.name_of(a.as_str()));
        let text = match &turn.before {
            None => match (&turn.actor, &actor_name) {
                (Some(who), Some(name)) if !self.is_self(who.as_str()) => {
                    format!("{name} added you to the group.")
                }
                _ => "The group was updated.".to_owned(),
            },
            Some(before) => {
                let lines = describe_group_change(
                    before,
                    &after,
                    actor_name.as_deref(),
                    &|id| self.name_of(id),
                    false,
                );
                match (&actor_name, lines.is_empty()) {
                    (_, false) => lines.join(" "),
                    (Some(name), true) => format!("{name} updated the group settings."),
                    (None, true) => "The group was updated.".to_owned(),
                }
            }
        };
        system(actor, text);
    }

    /// The name of a person in a system line.
    pub fn name_of(&self, id: &str) -> String {
        if self.is_self(id) {
            return "You".to_owned();
        }
        let directory = self.directory.borrow();
        let name = directory
            .contact(&ContactId::from(id))
            .map_or(id, |c| c.name.as_str());
        strip_bidi_controls(name).into_owned()
    }

    /// A one-line system message in a chat.
    pub fn emit_line(
        &self,
        chat: &ConversationId,
        author: &str,
        sent_at: Millis,
        text: String,
        kind: &str,
    ) {
        let message = system_line(chat.clone(), author, self.now(), sent_at, text, kind);
        self.emit(&Event::Message {
            message: Box::new(message),
            server_at: None,
        });
    }

    /// Lists again, trying once more at once: a second failure leaves the groups stale.
    async fn load_groups_again(self: &Rc<Self>) -> Result<()> {
        if self.load_groups(true).await.is_ok() {
            return Ok(());
        }
        let listed = self.load_groups(true).await;
        if listed.is_err() {
            self.directory.borrow_mut().invalidate_groups();
        }
        listed
    }

    async fn fetch_group_again(&self, group_id: &str) -> Result<Option<Conversation>> {
        if let Ok(group) = self.fetch_group(group_id).await {
            return Ok(group);
        }
        let group = self.fetch_group(group_id).await;
        if group.is_err() {
            self.directory.borrow_mut().invalidate_groups();
        }
        group
    }
}

/// Counts a batch out however its application ends.
struct Batch<'a>(&'a Cell<usize>);

impl Drop for Batch<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}
