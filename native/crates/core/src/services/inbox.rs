//! Applies what arrives about messages: to the history first, then to what is shown.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use indexmap::IndexMap;
use snowdrop_domain::conversation::LocalState;
use snowdrop_domain::editing::is_too_old_to_edit;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{
    MessageKind, MessageStatus, PollVote, Reaction, ReceiptStatus, SystemAction,
};
use snowdrop_domain::message_ops::{
    Edit, advance_status, apply_delete, apply_edit, apply_recipient_receipt, merge_duplicate,
    merge_receipts, react_to,
};
use snowdrop_domain::poll::{apply_poll_terminate, apply_poll_vote, poll_ended_text, poll_vote_of};
use snowdrop_domain::reaction_emoji::is_reaction_emoji;
use snowdrop_domain::text::strip_bidi_controls;
use snowdrop_domain::timeline_lines::pinned_text;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId, Seq};

use super::directory::Directory;
use super::early::Early;
use super::expiry::Expiry;
use super::held_ops::{MAX, Op, TTL};
use super::read_state::ReadState;
use super::{App, previews};
use crate::backend::{Edited, Event, IdentityTrust, MessageRef, ReceiptKind};
use crate::error::Result;
use crate::stores::conversations::Unread;
use crate::stores::identities::KnownTrust;
use crate::stores::message_requests::accept_for_outgoing;

/// What the inbox needs from those around it.
pub trait InboxHost {
    /// The user deleted it for themselves, or it expired: a second copy must not bring it back.
    fn was_deleted(&self, message: &MessageId) -> bool;
    /// The chat was cleared of what the server had received by then.
    fn cleared_up_to(&self, chat: &ConversationId) -> Option<Millis>;
    /// The message left the app for good: its files can go.
    fn release_attachments(&self, message: &Message);
    /// A message was dealt with, whatever became of it.
    fn message_handled(&self);
    fn news(&self, news: News);
}

/// Something happened that the user may want to hear of. It is stored and shown by now.
///
/// `live` is false for what waited behind the first sync. `server_at` is when the server got it.
#[derive(Clone, Debug)]
pub enum News {
    Message {
        message: Rc<Message>,
        live: bool,
        server_at: Option<Millis>,
    },
    Activity {
        what: Activity,
        /// As it stands now.
        message: Rc<Message>,
        who: ContactId,
        live: bool,
        server_at: Option<Millis>,
    },
    /// It is gone, and what was said of it no longer applies.
    Removed(Rc<Message>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Activity {
    /// Someone reacted to a message of ours, perhaps in place of an earlier reaction.
    Reacted {
        emoji: String,
        at: Millis,
    },
    ReactionTakenBack {
        emoji: String,
        at: Millis,
    },
    /// Someone chose something in a poll of ours.
    Voted,
    /// Someone ended their poll.
    PollEnded,
}

struct Reacted {
    chat: ConversationId,
    reaction: Reaction,
    remove: bool,
    server_at: Option<Millis>,
}

struct Voted {
    chat: ConversationId,
    vote: PollVote,
    server_at: Option<Millis>,
}

struct Ended {
    chat: ConversationId,
    poll: MessageRef,
    at: Millis,
    server_at: Option<Millis>,
}

enum PollNews {
    Voted(Voted),
    Ended(Ended),
}

struct Waiting<T> {
    message: MessageId,
    news: T,
    live: bool,
    at: Millis,
}

/// News of messages not here yet; it is news once they are. Oldest first.
struct Parked<T>(VecDeque<Waiting<T>>);

impl<T> Default for Parked<T> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<T> Parked<T> {
    fn park(&mut self, message: MessageId, news: T, live: bool, now: Millis) {
        self.prune(now);
        self.0.push_back(Waiting {
            message,
            news,
            live,
            at: now,
        });
        if self.0.len() > MAX {
            self.0.pop_front();
        }
    }

    /// The news of one message, and whether each came live.
    fn take(&mut self, message: &MessageId, now: Millis) -> Vec<(T, bool)> {
        self.prune(now);
        let (its, others) = self.0.drain(..).partition(|w| w.message == *message);
        self.0 = others;
        let its: VecDeque<Waiting<T>> = its;
        its.into_iter().map(|w| (w.news, w.live)).collect()
    }

    fn prune(&mut self, now: Millis) {
        self.0.retain(|w| now - w.at <= TTL);
    }
}

struct Inner {
    app: Rc<App>,
    early: Rc<Early>,
    directory: Directory,
    expiry: Expiry,
    reads: ReadState,
    host: Box<dyn InboxHost>,
    reactions: RefCell<Parked<Reacted>>,
    polls: RefCell<Parked<PollNews>>,
}

/// Cheap to clone: the clones are the same service.
#[derive(Clone)]
pub struct Inbox(Rc<Inner>);

impl fmt::Debug for Inbox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Inbox").finish_non_exhaustive()
    }
}

struct Changed {
    before: Message,
    after: Message,
}

impl Inbox {
    pub fn new(
        app: Rc<App>,
        early: Rc<Early>,
        directory: Directory,
        expiry: Expiry,
        reads: ReadState,
        host: impl InboxHost + 'static,
    ) -> Self {
        Self(Rc::new(Inner {
            app,
            early,
            directory,
            expiry,
            reads,
            host: Box::new(host),
            reactions: RefCell::default(),
            polls: RefCell::default(),
        }))
    }

    /// Forgets the news that waits: it is none after the next start.
    pub fn stop(&self) {
        self.0.reactions.take();
        self.0.polls.take();
    }

    /// Applies an event about messages; others are not its business.
    pub async fn apply(&self, event: Event, live: bool) -> Result<()> {
        match event {
            Event::Message { message, server_at } => self.message(*message, server_at, live).await,
            Event::Edited(edited) => self.edited(*edited).await,
            Event::Deleted {
                chat,
                target,
                by_admin,
            } => self.deleted(&chat, target.id(), by_admin).await,
            Event::Pinned {
                chat,
                target,
                pinned,
                by,
                at,
            } => self.pinned(chat, target.id(), pinned, by, at, live).await,
            Event::Reaction {
                chat,
                target,
                reaction,
                remove,
                server_at,
            } => {
                let reacted = Reacted {
                    chat,
                    reaction,
                    remove,
                    server_at,
                };
                self.reaction(&target, reacted, live).await
            }
            Event::PollVote {
                chat,
                target,
                vote,
                server_at,
            } => {
                let voted = Voted {
                    chat,
                    vote,
                    server_at,
                };
                self.voted(target.id(), voted, live).await
            }
            Event::PollEnded {
                chat,
                target,
                at,
                server_at,
            } => {
                let ended = Ended {
                    chat,
                    poll: target,
                    at,
                    server_at,
                };
                self.poll_ended(ended, live).await
            }
            Event::Receipt {
                from,
                sent_ats,
                kind,
            } => self.receipt(from, sent_ats, kind).await,
            _ => Ok(()),
        }
    }

    /// A message, or a line written as one.
    pub async fn message(
        &self,
        message: Message,
        server_at: Option<Millis>,
        live: bool,
    ) -> Result<()> {
        let done = self.store(message, server_at, live).await;
        self.0.host.message_handled();
        done
    }

    fn is_unwanted(&self, message: &Message, server_at: Option<Millis>) -> bool {
        let this = &self.0;
        if this.expiry.was_purged(&message.id) || this.host.was_deleted(&message.id) {
            return true;
        }
        // Compared with the server's time only: the sent time is the sender's clock.
        let cleared = this.host.cleared_up_to(&message.conversation_id);
        if server_at
            .zip(cleared)
            .is_some_and(|(at, cleared)| at <= cleared)
        {
            return true;
        }
        let due = message
            .expires_at
            .is_some_and(|at| at <= this.app.runtime.now());
        if due {
            this.expiry.remember(message.id.clone());
        }
        due
    }

    /// The line says that someone's key changed. Whether there is no need for it: a burst of held
    /// back messages brings one each, and one is enough while it is the newest.
    async fn key_changed(&self, line: &Message, contact: &ContactId) -> Result<bool> {
        let app = &self.0.app;
        let id = line.id.clone();
        // One seen before says nothing about a key the user has verified since. Decided before the
        // line is stored, so that failing to store it can't leave the badge on a changed key.
        if app.archive.run(move |h| h.get(&id)).await?.is_none() {
            let untrusted = KnownTrust::Key(IdentityTrust::Untrusted);
            app.stores
                .identities
                .update(|i| i.set_trust(contact, untrusted));
        }
        let messages = app.stores.messages.get();
        let window = messages.window(&line.conversation_id);
        let newest = window
            .filter(|w| w.at_present)
            .and_then(|w| w.messages().last());
        Ok(newest.is_some_and(|m| {
            m.kind == MessageKind::System && m.system_action == line.system_action
        }))
    }

    async fn store(
        &self,
        mut message: Message,
        server_at: Option<Millis>,
        live: bool,
    ) -> Result<()> {
        let this = &self.0;
        let (app, stores) = (&this.app, &this.app.stores);
        let me = app.self_id();
        if self.is_unwanted(&message, server_at) {
            return Ok(());
        }
        let ours = me.as_ref() == Some(&message.author_id);
        // Someone whose chat was deleted wrote again: that is a new request. A line of the
        // system's about them is not.
        if !ours && message.kind == MessageKind::Normal {
            let chat = &message.conversation_id;
            stores.local.update(|l| l.clear_deleted(chat));
        }
        if let Some(SystemAction::SafetyNumber { contact_id }) = message.system_action.clone()
            && self.key_changed(&message, &contact_id).await?
        {
            return Ok(());
        }
        let now = app.runtime.now();
        let held = std::slice::from_mut(&mut message);
        let applied = this.early.ops.borrow_mut().apply(held, now);
        if ours && let Some(early) = this.early.receipts.borrow_mut().take(message.sent_at, now) {
            message.status = advance_status(message.status, early.status);
            merge_receipts(&mut message.receipts, early.recipients.as_ref());
        }
        let saving = app.archive.run(move |h| h.upsert(message, merge_duplicate));
        let saved = match saving.await {
            Ok(saved) => saved,
            Err(error) => {
                this.early.ops.borrow_mut().restore(applied);
                return Err(error);
            }
        };
        let (message, created) = (Rc::new(saved.message), saved.created);
        self.show(&message, created && ours);
        if created {
            self.welcome(message, server_at, live).await?;
        }
        Ok(())
    }

    /// Brings a stored message into all that is shown.
    fn show(&self, message: &Rc<Message>, echo: bool) {
        let this = &self.0;
        let (app, stores) = (&this.app, &this.app.stores);
        let chat = &message.conversation_id;
        let real = message.kind == MessageKind::Normal;
        let me = app.self_id();
        stores
            .local
            .update(|l| accept_for_outgoing(l, me.as_ref(), [&**message]));
        stores
            .messages
            .update(|m| m.append_live(Message::clone(message)));
        // Lines of the system never move a chat up, nor list one.
        if real {
            stores
                .conversations
                .update(|c| c.bump_activity(chat, message.sent_at));
            this.directory.note_real(chat);
        }
        // The copy of a send of ours that still settles was given a later place than the send
        // has, so it would stand before a reply that came meanwhile. The send notes it itself.
        if !(echo && self.is_sending(chat)) {
            stores
                .conversations
                .update(|c| c.note_latest(Rc::clone(message)));
        }
        let now = app.runtime.now();
        stores
            .typing
            .update(|t| t.set(chat, &message.author_id, false, now));
        if real && stores.conversations.get().get(chat).is_none() {
            this.directory.found_by(message);
        }
        if let Some(at) = message.expires_at {
            this.expiry.note_expiry(at);
        }
        this.reads.note_arrival(message);
    }

    /// A row of ours is on its way. A failed one never settles by itself, so it does not count.
    fn is_sending(&self, chat: &ConversationId) -> bool {
        let messages = self.0.app.stores.messages.get();
        let on_its_way = |m: &Message| m.id.is_pending() && m.status == MessageStatus::Pending;
        messages
            .window(chat)
            .is_some_and(|w| w.newest_where(on_its_way).is_some())
    }

    /// What a message brings that was not here before; a second copy brings none of it.
    async fn welcome(
        &self,
        message: Rc<Message>,
        server_at: Option<Millis>,
        live: bool,
    ) -> Result<()> {
        let this = &self.0;
        if message.kind == MessageKind::Normal {
            let chat = &message.conversation_id;
            this.app.stores.local.update(|l| l.unarchive(chat));
        }
        if this.reads.was_read_elsewhere(&message) {
            this.reads.claim_read(&message).await?;
        }
        self.count(&message).await?;
        this.host.news(News::Message {
            message: Rc::clone(&message),
            live,
            server_at,
        });
        self.catch_up_on(&message, live).await
    }

    /// Reads it, if the user is looking or wrote it themselves; else it is unread.
    async fn count(&self, message: &Message) -> Result<()> {
        let this = &self.0;
        let stores = &this.app.stores;
        let chat = &message.conversation_id;
        let (Some(me), Some(seq)) = (this.app.self_id(), message.seq) else {
            return Ok(());
        };
        if message.author_id == me {
            // Written on another device, which has read what came before.
            this.reads.note_own_message(message).await?;
        } else if self.is_looking(chat) {
            self.move_marker(chat, seq);
            this.reads.mark_read(chat).await?;
        } else {
            stores
                .conversations
                .update(|c| c.apply_incoming(message, &me));
        }
        Ok(())
    }

    fn is_looking(&self, chat: &ConversationId) -> bool {
        let stores = &self.0.app.stores;
        // One marked unread by hand stays so until the user does something in it.
        let kept_unread = |l: &LocalState| l.marked_unread;
        let local = stores.local.get();
        !local.conversation(chat).is_some_and(kept_unread) && stores.ui.get().viewing(chat)
    }

    /// What is read as it arrives starts no "New" line: a marker at the newest message goes along.
    /// One left behind by unread messages stays.
    fn move_marker(&self, chat: &ConversationId, seq: Seq) {
        let stores = &self.0.app.stores;
        let marker = stores.ui.get().unread_marker(chat);
        let conversations = stores.conversations.get();
        let at_end = marker.is_some() && marker == conversations.read_cursor(chat);
        if at_end && conversations.unread(chat) == Unread::default() {
            stores.ui.update(|u| u.set_unread_marker(chat, Some(seq)));
        }
    }

    /// A message of ours, sent from here, has its real id now: what came before that is news.
    pub async fn sent(&self, message: &Rc<Message>) -> Result<()> {
        self.catch_up_on(message, true).await
    }

    async fn catch_up_on(&self, message: &Rc<Message>, live: bool) -> Result<()> {
        if self.0.app.is_self(&message.author_id) {
            self.tell_parked_reactions(message, live).await?;
        }
        if message.poll.is_some() {
            self.tell_parked_poll_news(message, live).await?;
        }
        Ok(())
    }

    /// Changes a message where it is stored and where it is shown. `None`: it is not here, and
    /// the change waits for it.
    async fn change(
        &self,
        chat: &ConversationId,
        id: &MessageId,
        op: Op,
    ) -> Result<Option<Changed>> {
        let this = &self.0;
        let (target, stored_op) = (id.clone(), Arc::clone(&op));
        let changed = this
            .app
            .archive
            .run(move |h| {
                let Some(before) = h.get(&target)? else {
                    return Ok(None);
                };
                let changed = h.update(&target, |mut m| {
                    stored_op(&mut m);
                    m
                })?;
                Ok(changed.map(|after| Changed { before, after }))
            })
            .await?;
        if changed.is_some() {
            this.app
                .stores
                .messages
                .update(|m| m.update(chat, id, |m| op(m)));
            previews::follow(&this.app, chat, id, |m| op(m));
        } else {
            let now = this.app.runtime.now();
            this.early.ops.borrow_mut().hold(id.clone(), op, now);
        }
        Ok(changed)
    }

    async fn edited(&self, edited: Edited) -> Result<()> {
        let id = edited.target.id();
        let chat = edited.chat.clone();
        let me = self.0.app.self_id();
        let op = move |m: &mut Message| {
            let too_late = |at| is_too_old_to_edit(m, at, me.as_ref());
            if !edited.server_at.is_some_and(too_late) {
                let edit = Edit {
                    body: edited.body.clone(),
                    ranges: edited.ranges.clone(),
                    edited_at: edited.edited_at,
                    previews: Some(edited.previews.clone()),
                    sent_emoji: None,
                };
                apply_edit(m, edit);
            }
        };
        self.change(&chat, &id, Arc::new(op)).await?;
        Ok(())
    }

    async fn deleted(
        &self,
        chat: &ConversationId,
        id: MessageId,
        by_admin: Option<ContactId>,
    ) -> Result<()> {
        let op = move |m: &mut Message| apply_delete(m, by_admin.as_ref());
        let Some(Changed { before, .. }) = self.change(chat, &id, Arc::new(op)).await? else {
            return Ok(());
        };
        let this = &self.0;
        this.host.release_attachments(&before);
        if let Some(me) = this.app.self_id() {
            let conversations = &this.app.stores.conversations;
            conversations.update(|c| c.apply_removal(&before, &me));
        }
        self.removed(&before);
        Ok(())
    }

    /// A message is gone, deleted for everyone or expired, and so is what was said about it.
    pub fn removed(&self, message: &Message) {
        let app = &self.0.app;
        if app.is_self(&message.author_id) {
            let local = &app.stores.local;
            local.update(|l| l.drop_unread_activity(message.sent_at));
        }
        let message = Rc::new(message.clone());
        self.0.host.news(News::Removed(message));
    }

    async fn pinned(
        &self,
        chat: ConversationId,
        id: MessageId,
        pinned: bool,
        by: ContactId,
        at: Millis,
        live: bool,
    ) -> Result<()> {
        let op = move |m: &mut Message| {
            if !pinned {
                m.pinned = None;
            } else if !m.deleted {
                m.pinned = Some(true);
            }
        };
        let changed = self.change(&chat, &id, Arc::new(op)).await?;
        let Some(Changed { before, .. }) = changed.filter(|_| pinned) else {
            return Ok(());
        };
        if before.conversation_id != chat || before.deleted {
            return Ok(());
        }
        let name = self.name_in_line(&by);
        let notice = Message {
            system_action: Some(SystemAction::GoToMessage { message_id: id }),
            ..self.line(
                chat,
                by,
                at,
                "pin",
                pinned_text(&strip_bidi_controls(&name)),
            )
        };
        self.message(notice, None, live).await
    }

    fn name_in_line(&self, who: &ContactId) -> String {
        if self.0.app.is_self(who) {
            "You".into()
        } else {
            self.0.app.stores.contacts.get().display_name(who).into()
        }
    }

    fn line(
        &self,
        chat: ConversationId,
        who: ContactId,
        at: Millis,
        kind: &str,
        text: String,
    ) -> Message {
        Message {
            id: MessageId::system(&who, at, kind),
            received_at: self.0.app.runtime.now(),
            status: MessageStatus::Sent,
            kind: MessageKind::System,
            system_text: Some(text),
            ..Message::new(chat, who, at)
        }
    }

    /// A reaction to a message of ours is news, and unread until its chat is read. Our other
    /// devices hear of that, so that the phone takes its notification back, or never shows one.
    async fn reaction(&self, target: &MessageRef, reacted: Reacted, live: bool) -> Result<()> {
        // Whatever the backend says, free text is no reaction.
        if !is_reaction_emoji(&reacted.reaction.emoji) {
            return Ok(());
        }
        let id = target.id();
        let who = reacted.reaction.author_id.clone();
        if reacted.remove {
            self.0.early.taken_back.note(&id, &who);
        }
        let (chat, reaction, remove) = (
            reacted.chat.clone(),
            reacted.reaction.clone(),
            reacted.remove,
        );
        let op = move |m: &mut Message| {
            // It can't reach into a chat it was not sent to.
            if !m.deleted && m.conversation_id == chat {
                react_to(m, reaction.clone(), remove);
            }
        };
        let changed = self.change(&reacted.chat, &id, Arc::new(op)).await?;
        let app = &self.0.app;
        if app.is_self(&who) {
            // Made on another device: it counts for the quick reactions as one made here does.
            let emoji = &reacted.reaction.emoji;
            let is_new = changed.is_some_and(|Changed { before, .. }| {
                before.conversation_id == reacted.chat
                    && !before.deleted
                    && before.reactions.iter().all(|r| r.emoji != *emoji)
            });
            if is_new && !remove {
                app.stores.local.update(|l| l.note_reaction_used(emoji));
            }
            return Ok(());
        }
        if !app.is_self(&target.author) {
            return Ok(());
        }
        let Some(Changed { before, after }) = changed else {
            let now = app.runtime.now();
            self.0.reactions.borrow_mut().park(id, reacted, live, now);
            return Ok(());
        };
        if before.conversation_id != reacted.chat || before.deleted {
            return Ok(());
        }
        let previous = before.reactions.iter().find(|r| r.author_id == who);
        let had_it = previous.is_some_and(|r| r.emoji == reacted.reaction.emoji);
        // The same again is no news, nor is taking back what is not there.
        if had_it != remove {
            return Ok(());
        }
        if !remove {
            self.note_activity(&after).await?;
        } else if !has_activity_of_others(&after) {
            app.stores
                .local
                .update(|l| l.drop_unread_activity(after.sent_at));
        }
        self.tell_reaction(Rc::new(after), reacted, live);
        Ok(())
    }

    fn tell_reaction(&self, message: Rc<Message>, reacted: Reacted, live: bool) {
        let Reaction {
            emoji,
            author_id,
            at,
        } = reacted.reaction;
        self.0.host.news(News::Activity {
            what: if reacted.remove {
                Activity::ReactionTakenBack { emoji, at }
            } else {
                Activity::Reacted { emoji, at }
            },
            message,
            who: author_id,
            live,
            server_at: reacted.server_at,
        });
    }

    /// The reactions that came before this message of ours; they are applied to it already.
    async fn tell_parked_reactions(&self, message: &Rc<Message>, live: bool) -> Result<()> {
        let now = self.0.app.runtime.now();
        let parked = self.0.reactions.borrow_mut().take(&message.id, now);
        let mut last = IndexMap::new();
        for (reacted, was_live) in parked {
            last.insert(reacted.reaction.author_id.clone(), (reacted, was_live));
        }
        for (reacted, was_live) in last.into_values() {
            let stands = message.reactions.iter().any(|r| {
                r.author_id == reacted.reaction.author_id && r.emoji == reacted.reaction.emoji
            });
            if !reacted.remove && reacted.chat == message.conversation_id && stands {
                self.note_activity(message).await?;
                self.tell_reaction(Rc::clone(message), reacted, live && was_live);
            }
        }
        Ok(())
    }

    /// Someone did something with a message of ours: unread, or read at once if the user looks.
    async fn note_activity(&self, message: &Message) -> Result<()> {
        let chat = &message.conversation_id;
        let local = &self.0.app.stores.local;
        local.update(|l| l.note_unread_activity(chat, message.sent_at));
        if self.is_looking(chat) {
            self.0.reads.mark_read(chat).await?;
        }
        Ok(())
    }

    async fn voted(&self, id: MessageId, voted: Voted, live: bool) -> Result<()> {
        let (chat, vote) = (voted.chat.clone(), voted.vote.clone());
        let op = move |m: &mut Message| {
            if m.conversation_id == chat {
                apply_poll_vote(m, vote.clone());
            }
        };
        let app = &self.0.app;
        let Some(changed) = self.change(&voted.chat, &id, Arc::new(op)).await? else {
            let now = app.runtime.now();
            let mut polls = self.0.polls.borrow_mut();
            polls.park(id, PollNews::Voted(voted), live, now);
            return Ok(());
        };
        let Changed { before, after } = changed;
        // The same choice sent again with a higher count is no news.
        let previous = before.poll.as_ref();
        let previous = previous.and_then(|p| poll_vote_of(p, &voted.vote.voter_id));
        let same = previous.is_some_and(|p| same_choice(p, &voted.vote));
        if before != after && !same && self.is_news(&after, &voted.vote) {
            self.note_activity(&after).await?;
            self.tell_vote(Rc::new(after), voted, live);
        }
        Ok(())
    }

    /// Someone else chose something in a poll of ours.
    fn is_news(&self, poll: &Message, vote: &PollVote) -> bool {
        let app = &self.0.app;
        app.is_self(&poll.author_id)
            && !app.is_self(&vote.voter_id)
            && !vote.option_indexes.is_empty()
    }

    fn tell_vote(&self, message: Rc<Message>, voted: Voted, live: bool) {
        self.0.host.news(News::Activity {
            what: Activity::Voted,
            message,
            who: voted.vote.voter_id,
            live,
            server_at: voted.server_at,
        });
    }

    async fn poll_ended(&self, ended: Ended, live: bool) -> Result<()> {
        let (chat, at) = (ended.chat.clone(), ended.at);
        let op = move |m: &mut Message| {
            if m.conversation_id == chat {
                apply_poll_terminate(m, Some(at));
            }
        };
        let id = ended.poll.id();
        let Some(changed) = self.change(&ended.chat, &id, Arc::new(op)).await? else {
            let now = self.0.app.runtime.now();
            let mut polls = self.0.polls.borrow_mut();
            polls.park(id, PollNews::Ended(ended), live, now);
            return Ok(());
        };
        if changed.before != changed.after {
            self.tell_end(changed.after, ended, live).await?;
        }
        Ok(())
    }

    /// Says in the chat who ended the poll.
    async fn tell_end(&self, poll: Message, ended: Ended, live: bool) -> Result<()> {
        let Some(question) = poll.poll.as_ref().map(|p| p.question.clone()) else {
            return Ok(());
        };
        let who = ended.poll.author;
        let text = poll_ended_text(&self.name_in_line(&who), &question);
        let notice = self.line(ended.chat, who.clone(), ended.at, "poll-end", text);
        // Boxed, as storing a poll can lead here.
        Box::pin(self.message(notice, None, live)).await?;
        if !self.0.app.is_self(&who) {
            self.0.host.news(News::Activity {
                what: Activity::PollEnded,
                message: Rc::new(poll),
                who,
                live,
                server_at: ended.server_at,
            });
        }
        Ok(())
    }

    /// The votes and the end that came before this poll; they are applied to it already.
    async fn tell_parked_poll_news(&self, message: &Rc<Message>, live: bool) -> Result<()> {
        let now = self.0.app.runtime.now();
        let parked = self.0.polls.borrow_mut().take(&message.id, now);
        let mut end = None;
        let mut told = HashSet::new();
        for (news, was_live) in parked {
            let live = live && was_live;
            match news {
                // The voter's last answer only: the others have another count by now.
                PollNews::Voted(voted) => {
                    let standing = message.poll.as_ref();
                    let standing = standing.and_then(|p| poll_vote_of(p, &voted.vote.voter_id));
                    if voted.chat == message.conversation_id
                        && standing == Some(&voted.vote)
                        && self.is_news(message, &voted.vote)
                        && told.insert(voted.vote.voter_id.clone())
                    {
                        self.note_activity(message).await?;
                        self.tell_vote(Rc::clone(message), voted, live);
                    }
                }
                PollNews::Ended(ended) => {
                    let took = message.poll.as_ref().is_some_and(|p| p.ended)
                        && ended.chat == message.conversation_id;
                    if took && end.is_none() {
                        end = Some((ended, live));
                    }
                }
            }
        }
        if let Some((ended, live)) = end {
            self.tell_end(Message::clone(message), ended, live).await?;
        }
        Ok(())
    }

    async fn receipt(
        &self,
        from: ContactId,
        sent_ats: Vec<Millis>,
        kind: ReceiptKind,
    ) -> Result<()> {
        let this = &self.0;
        let Some(me) = this.app.self_id() else {
            return Ok(());
        };
        let now = this.app.runtime.now();
        let (status, receipt) = match kind {
            ReceiptKind::Delivered => (MessageStatus::Delivered, ReceiptStatus::Delivered),
            ReceiptKind::Read | ReceiptKind::Viewed => (MessageStatus::Read, ReceiptStatus::Read),
        };
        let who = from.clone();
        let op = move |m: &mut Message| {
            m.status = advance_status(m.status, status);
            apply_recipient_receipt(&mut m.receipts, &who, receipt, now);
        };
        let stored_op = op.clone();
        let updated = this
            .app
            .archive
            .run(move |h| {
                let mut updated = Vec::with_capacity(sent_ats.len());
                for sent_at in sent_ats {
                    let id = MessageId::new(&me, sent_at);
                    let message = h.update(&id, |mut m| {
                        stored_op(&mut m);
                        m
                    })?;
                    updated.push((id, sent_at, message.map(|m| m.conversation_id)));
                }
                Ok(updated)
            })
            .await?;
        for (id, sent_at, chat) in updated {
            if let Some(chat) = chat {
                this.app
                    .stores
                    .messages
                    .update(|m| m.update(&chat, &id, &op));
            } else {
                // The answer to the send is still to come, and with it the message.
                let mut receipts = this.early.receipts.borrow_mut();
                receipts.hold(sent_at, &from, receipt, now);
            }
        }
        Ok(())
    }
}

/// Whether someone else's reaction or vote is still on this message of ours.
fn has_activity_of_others(message: &Message) -> bool {
    let me = &message.author_id;
    let mut votes = message.poll.iter().flat_map(|p| &p.votes);
    message.reactions.iter().any(|r| r.author_id != *me)
        || votes.any(|v| v.voter_id != *me && !v.option_indexes.is_empty())
}

/// The same set, in whatever order.
fn same_choice(a: &PollVote, b: &PollVote) -> bool {
    a.option_indexes.len() == b.option_indexes.len()
        && a.option_indexes
            .iter()
            .all(|i| b.option_indexes.contains(i))
}
