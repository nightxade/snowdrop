//! Sending, and changing what was sent.
//!
//! What the user does shows at once. A message is a pending row, with its place in the chat already
//! reserved, stored together with what is to be sent, so that a restart loses nothing. Once the
//! backend answers, the row becomes the real message.
//!
//! A message still on its way can be edited, reacted to or deleted too: that shows, waits, and goes
//! out against the real message. If the send failed, an edit changes what the next try sends, and a
//! delete drops the message.
//!
//! Whatever is asked here runs to its end: leaving a screen never cuts a send short.

mod actions;
mod change;
mod delivery;
mod draft;
mod files;
pub mod outbox;
mod polls;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use futures_channel::oneshot;
use futures_util::future::{LocalBoxFuture, Shared};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{MessageKind, MessageStatus, PollContent, Quote, StickerContent};
use snowdrop_domain::message_actions::{Refusal, change_refusal, send_refusal};
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_domain::poll::poll_problem;
use snowdrop_domain::text::trim;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};
use snowdrop_history::History;

use super::sent_markers::SentMarkers;
use super::sync::Sync;
use super::{App, previews};
use crate::backend::{
    Feature, OutgoingContent, OutgoingFile, OutgoingPoll, OutgoingText, SendInput,
};
use crate::emitter::Emitter;
use crate::error::{Error, ErrorKind, Result};
use crate::stores::custom_emoji::RecentImages;
use change::{Ongoing, Reactions, Sequences};
use files::LocalFiles;

pub use actions::EditPreview;
pub use draft::{DraftFormat, DraftPipeline, MESSAGE_TOO_LONG, OutgoingDraft, Unchanged};
pub use polls::PollOutcome;

/// Signal's apps say "typing" again about this often.
pub const TYPING_REFRESH_MS: Millis = 10_000;

/// Said instead of a bare "failed" when what was to be sent can no longer be read.
pub const ATTACHMENTS_LOST: &str = "attachment lost — re-attach to retry";

/// A send stopped because someone's safety number changed. Its message is a failed one that names
/// them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityBlocked {
    pub chat: ConversationId,
    pub nonce: String,
    pub contacts: Vec<ContactId>,
    /// When the user asked for the send, or last for another try: whether to put a dialog in their
    /// way depends on what they did since.
    pub started_at: Millis,
}

/// A message that is not acknowledged yet.
struct Outgoing {
    nonce: String,
    chat: ConversationId,
    created_at: Millis,
    input: RefCell<SendInput>,
    in_flight: Cell<bool>,
    /// Done to it by the user while it was on its way, to be told to the backend after it.
    queue: RefCell<Vec<Ongoing>>,
    /// The reactions of `queue`, by their place in it, once their turns have begun.
    reactions: RefCell<Vec<(usize, LocalBoxFuture<'static, Result<()>>)>>,
    /// When the user asked for it, or last for another try.
    requested_at: Cell<Option<Millis>>,
    /// Its chat was deleted while it was on its way: nothing is to be left of it.
    abandoned: Cell<bool>,
}

struct Inner {
    app: Rc<App>,
    sync: Sync,
    markers: SentMarkers,
    pipeline: Rc<dyn DraftPipeline>,
    nonces: Box<dyn Fn() -> String>,
    blocked: Emitter<IdentityBlocked>,

    /// By nonce.
    outgoing: RefCell<HashMap<String, Rc<Outgoing>>>,
    /// Acknowledged, and being recorded.
    landing: RefCell<Vec<Rc<Outgoing>>>,
    /// Tries that have not ended, by nonce.
    tries: RefCell<HashMap<String, Shared<oneshot::Receiver<()>>>>,
    sequences: Sequences,
    reactions: Reactions,
    votes: RefCell<HashMap<MessageId, polls::Voting>>,
    /// When each chat was last told that the user types.
    typing: RefCell<HashMap<ConversationId, Millis>>,
    files: LocalFiles,
    images: RefCell<RecentImages>,
}

/// Cheap to clone: the clones are the same service.
#[derive(Clone)]
pub struct SendService(Rc<Inner>);

impl fmt::Debug for SendService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SendService")
            .field("outgoing", &self.0.outgoing.borrow().len())
            .field("changing", &!self.0.sequences.is_empty())
            .finish_non_exhaustive()
    }
}

impl SendService {
    /// `nonces` makes up a name for each message, never the same twice.
    pub fn new(
        app: Rc<App>,
        sync: Sync,
        markers: SentMarkers,
        pipeline: Rc<dyn DraftPipeline>,
        nonces: impl Fn() -> String + 'static,
    ) -> Self {
        Self(Rc::new(Inner {
            app,
            sync,
            markers,
            pipeline,
            nonces: Box::new(nonces),
            blocked: Emitter::default(),
            outgoing: RefCell::default(),
            landing: RefCell::default(),
            tries: RefCell::default(),
            sequences: Sequences::default(),
            reactions: Reactions::default(),
            votes: RefCell::default(),
            typing: RefCell::default(),
            files: LocalFiles::default(),
            images: RefCell::default(),
        }))
    }

    /// Sends that a changed safety number stopped, for those the user just asked for.
    pub fn identity_blocked(&self) -> &Emitter<IdentityBlocked> {
        &self.0.blocked
    }

    /// The bytes of a file of the user's own that only this session has: one not sent yet, or one
    /// the history could not take. Others are kept there, or come from the backend.
    pub fn local_file(&self, attachment: &str) -> Option<OutgoingFile> {
        self.0.files.get(attachment)
    }

    // Who, and whether

    fn me(&self) -> Result<ContactId> {
        let none = || Error::new(ErrorKind::NoAccount, "No account is connected");
        self.0.app.self_id().ok_or_else(none)
    }

    /// Why nothing may be sent into this chat as things are now. Every way of sending asks. A
    /// request is no reason: writing to someone accepts them.
    fn refusal(&self, chat: &ConversationId) -> Option<Refusal> {
        let stores = &self.0.app.stores;
        let (conversations, contacts) = (stores.conversations.get(), stores.contacts.get());
        let contact = |id: &str| -> Option<&Contact> {
            contacts.get(&ContactId::from(id)).map(AsRef::as_ref)
        };
        let chat = conversations.get(chat).map(AsRef::as_ref);
        send_refusal(chat, &contact, stores.session.get().self_id())
    }

    fn require_sendable(&self, chat: &ConversationId) -> Result<()> {
        match self.refusal(chat) {
            Some(refusal) => Err(Error::refused(refusal.message())),
            None => Ok(()),
        }
    }

    /// Why the timer or the details of a chat cannot be changed for everyone now.
    pub fn change_refusal(&self, chat: &ConversationId) -> Option<Refusal> {
        let stores = &self.0.app.stores;
        let (conversations, contacts) = (stores.conversations.get(), stores.contacts.get());
        let contact = |id: &str| -> Option<&Contact> {
            contacts.get(&ContactId::from(id)).map(AsRef::as_ref)
        };
        change_refusal(conversations.get(chat).map(AsRef::as_ref), &contact)
    }

    // Sending

    /// Sends a draft. Answers with the message's nonce, the name to retry or discard it by, or with
    /// `None` if there was nothing to send. A send that fails is a failed message, not an error: an
    /// error means that there is no message, and the draft is still the user's.
    pub fn send(
        &self,
        draft: OutgoingDraft,
    ) -> impl Future<Output = Result<Option<String>>> + use<> {
        let this = self.clone();
        self.run(async move { this.send_draft(draft).await })
    }

    async fn send_draft(&self, draft: OutgoingDraft) -> Result<Option<String>> {
        let me = self.me()?;
        let draft = self.0.pipeline.transform(draft);
        self.require_sendable(&draft.chat)?;
        let text = self.compose(&draft.text, &draft.mentions, draft.format);
        if trim(&text.body).is_empty() && draft.files.is_empty() {
            return Ok(None);
        }
        draft::require_sendable_length(&text.body)?;
        // Before anything is stored for a file that can never go out.
        draft::require_sendable_files(&draft.files)?;

        let nonce = (self.0.nonces)();
        let used = self.used_emoji(&text.body, &[]).await?;
        let shown_files = draft.files.iter().enumerate();
        let attachments =
            shown_files.map(|(at, file)| draft::shown_file(file, draft::file_id(&nonce, at)));
        let shown_preview = draft.preview.as_ref();
        let previews = shown_preview.map(|p| draft::shown_preview(p, &nonce));
        let pending = Message {
            body: text.body.clone(),
            ranges: text.ranges.clone(),
            attachments: attachments.collect::<Result<_>>()?,
            previews: previews.transpose()?.map(|preview| vec![preview]),
            // Even when there are none: that says it was looked at.
            sent_emoji: Some(used.refs),
            ..self.pending_row(&nonce, &draft.chat, me, draft.quote.clone())
        };
        let content = OutgoingText {
            body: text.body,
            ranges: text.ranges,
            files: draft.files,
            custom_emoji: if self.0.app.can(Feature::CustomEmojiDelivery) {
                used.images
            } else {
                Vec::new()
            },
            preview: draft.preview,
        };
        let input = SendInput {
            chat: draft.chat,
            content: OutgoingContent::Text(content),
            quote: draft.quote,
        };
        self.stage(&nonce, input, pending).await?;
        Ok(Some(nonce))
    }

    /// A sticker is the whole message, with a quote at most.
    pub fn send_sticker(
        &self,
        chat: ConversationId,
        sticker: StickerContent,
        quote: Option<Quote>,
    ) -> impl Future<Output = Result<String>> + use<> {
        let this = self.clone();
        self.run(async move {
            let me = this.me()?;
            this.require_sendable(&chat)?;
            let nonce = (this.0.nonces)();
            let sticker = StickerContent {
                emoji: sticker.emoji.filter(|e| !e.is_empty()),
                url: sticker.url.filter(|u| !u.is_empty()),
                // The picker has none; a sticker forwarded from the archive may.
                backup_attachment: None,
                ..sticker
            };
            let pending = Message {
                sticker: Some(sticker.clone()),
                ..this.pending_row(&nonce, &chat, me, quote.clone())
            };
            let input = SendInput {
                chat,
                content: OutgoingContent::Sticker(sticker),
                quote,
            };
            this.stage(&nonce, input, pending).await?;
            Ok(nonce)
        })
    }

    /// A poll is the whole message. `None` where the backend has no polls.
    pub fn send_poll(
        &self,
        chat: ConversationId,
        poll: OutgoingPoll,
    ) -> impl Future<Output = Result<Option<String>>> + use<> {
        let this = self.clone();
        self.run(async move {
            if !this.0.app.can(Feature::Polls) {
                return Ok(None);
            }
            let me = this.me()?;
            this.require_sendable(&chat)?;
            let poll = poll.tidied();
            // The dialog never offers one.
            if poll_problem(&poll.question, &poll.options).is_some() {
                return Err(Error::refused("This poll can't be sent."));
            }
            let nonce = (this.0.nonces)();
            let pending = Message {
                poll: Some(fresh_poll(&poll)),
                ..this.pending_row(&nonce, &chat, me, None)
            };
            let input = SendInput {
                chat,
                content: OutgoingContent::Poll(poll),
                quote: None,
            };
            this.stage(&nonce, input, pending).await?;
            Ok(Some(nonce))
        })
    }

    fn pending_row(
        &self,
        nonce: &str,
        chat: &ConversationId,
        me: ContactId,
        quote: Option<Quote>,
    ) -> Message {
        Message {
            id: MessageId::pending(nonce),
            quote,
            status: MessageStatus::Pending,
            nonce: Some(nonce.to_owned()),
            ..Message::new(chat.clone(), me, self.0.app.runtime.now())
        }
    }

    /// Shows the pending row, stores it with what is to be sent, and sends.
    async fn stage(&self, nonce: &str, input: SendInput, mut pending: Message) -> Result<()> {
        let app = &self.0.app;
        let stores = &app.stores;
        let (chat, now) = (input.chat.clone(), pending.sent_at);
        // Reserved first, so that the message keeps its place however long the send takes.
        pending.seq = Some(app.archive.run(History::allocate_seq).await?);
        self.0.files.hold(nonce, &input);
        let out = self.track(nonce, now, input.clone());
        out.requested_at.set(Some(now));

        stores.messages.update(|m| m.append_live(pending.clone()));
        stores.conversations.update(|c| {
            c.bump_activity(&chat, now);
            c.note_latest(Rc::new(pending.clone()));
        });
        self.0.typing.borrow_mut().remove(&chat);
        // Writing to someone accepts them, as in Signal: their app gets the user's profile with
        // the first message. It also brings an archived chat back to the list.
        stores.local.update(|l| {
            l.mark_accepted(&chat, now);
            l.unarchive(&chat);
        });

        let name = nonce.to_owned();
        let staged = app.archive.run(move |h| {
            // Together, so that a crash leaves both or neither.
            let entry = outbox::entry(name, now, &input)?;
            h.stage_outgoing(&pending, &entry)
        });
        if let Err(error) = staged.await {
            // Nothing will send it, so no row stays: the composer gives the draft back.
            self.forget(nonce);
            log::error!("saving a message to send failed: {error}");
            self.take_off_screen(&chat, nonce).await;
            return Err(error);
        }
        if !self.0.outgoing.borrow().contains_key(nonce) {
            // Discarded, or its chat deleted, while it was being stored.
            self.forget(nonce);
            self.discard_stored(nonce).await?;
            self.take_off_screen(&chat, nonce).await;
            return Ok(());
        }
        self.attempt(&out).await;
        Ok(())
    }

    fn track(&self, nonce: &str, created_at: Millis, input: SendInput) -> Rc<Outgoing> {
        let out = Rc::new(Outgoing {
            nonce: nonce.to_owned(),
            chat: input.chat.clone(),
            created_at,
            input: RefCell::new(input),
            in_flight: Cell::new(false),
            queue: RefCell::default(),
            reactions: RefCell::default(),
            requested_at: Cell::new(None),
            abandoned: Cell::new(false),
        });
        let mut outgoing = self.0.outgoing.borrow_mut();
        outgoing.insert(nonce.to_owned(), Rc::clone(&out));
        out
    }

    fn outgoing(&self, nonce: &str) -> Option<Rc<Outgoing>> {
        self.0.outgoing.borrow().get(nonce).cloned()
    }

    /// The message that `id` is the pending row of.
    fn outgoing_of(&self, message: &Message) -> Option<Rc<Outgoing>> {
        let nonce = message.nonce.as_deref()?;
        self.outgoing(nonce).filter(|_| message.id.is_pending())
    }

    /// Lets go of a message that will not be sent.
    fn forget(&self, nonce: &str) {
        self.0.outgoing.borrow_mut().remove(nonce);
        self.0.files.release(nonce);
    }

    /// The row goes, and the newest message that remains is the chat's preview.
    async fn take_off_screen(&self, chat: &ConversationId, nonce: &str) {
        let id = MessageId::pending(nonce);
        let stores = &self.0.app.stores;
        stores
            .messages
            .update(|m| m.remove(chat, std::slice::from_ref(&id)));
        if let Err(error) = previews::replace(&self.0.app, chat, &id).await {
            log::debug!("a preview stays as it is: {error}");
        }
    }

    fn discard_stored(&self, nonce: &str) -> LocalBoxFuture<'static, Result<()>> {
        let nonce = nonce.to_owned();
        self.0.app.archive.run(move |h| h.discard_outgoing(&nonce))
    }

    /// Whether the send was refused: its message waits in the chat for another try. One that may
    /// have gone out does not count, as it can be in the chat already.
    pub async fn has_failed(&self, nonce: &str) -> Result<bool> {
        let id = MessageId::pending(nonce);
        let row = self.0.app.archive.run(move |h| h.get(&id)).await?;
        Ok(row.is_some_and(|m| m.status == MessageStatus::Failed && !m.send_unconfirmed))
    }

    /// Sends a failed message again, as it was or as it was edited since. An error means that the
    /// chat can't be written in now.
    pub fn retry(&self, nonce: &str) -> impl Future<Output = Result<()>> + use<> {
        let (this, nonce) = (self.clone(), nonce.to_owned());
        self.run(async move {
            let Some(out) = this.outgoing(&nonce).filter(|o| !o.in_flight.get()) else {
                return Ok(());
            };
            this.require_sendable(&out.chat)?;
            // Before anything waits: a double click must not send it twice.
            out.in_flight.set(true);
            out.requested_at.set(Some(this.0.app.runtime.now()));
            let again = |m: &mut Message| {
                m.status = MessageStatus::Pending;
                m.blocked_by_identity = None;
                m.send_unconfirmed = false;
            };
            let id = MessageId::pending(&nonce);
            let messages = &this.0.app.stores.messages;
            messages.update(|m| m.update(&out.chat, &id, again));
            if let Err(error) = this.change_stored(&id, again).await {
                // It shows as sending, so it is sent; how that ends is stored again.
                log::error!("saving a retry failed: {error}");
            }
            this.attempt(&out).await;
            Ok(())
        })
    }

    /// Drops a message that never went out.
    pub fn discard(
        &self,
        chat: &ConversationId,
        nonce: &str,
    ) -> impl Future<Output = Result<()>> + use<> {
        let (this, chat, nonce) = (self.clone(), chat.clone(), nonce.to_owned());
        self.run(async move { this.discard_now(&chat, &nonce).await })
    }

    async fn discard_now(&self, chat: &ConversationId, nonce: &str) -> Result<()> {
        if self.outgoing(nonce).is_some_and(|out| out.in_flight.get()) {
            return Ok(());
        }
        self.forget(nonce);
        let id = MessageId::pending(nonce);
        let messages = &self.0.app.stores.messages;
        messages.update(|m| m.remove(chat, &[id]));
        self.discard_stored(nonce).await?;
        self.take_off_screen(chat, nonce).await;
        Ok(())
    }

    /// The chat was deleted: what waits to be sent into it is forgotten, and what is on its way is
    /// neither stored nor shown when it is answered.
    pub fn forget_chat(&self, chat: &ConversationId) {
        let outgoing: Vec<_> = self.0.outgoing.borrow().values().cloned().collect();
        for out in outgoing.iter().filter(|out| out.chat == *chat) {
            if out.in_flight.get() {
                out.abandoned.set(true);
            } else {
                self.forget(&out.nonce);
            }
        }
        for out in self.0.landing.borrow().iter() {
            if out.chat == *chat {
                out.abandoned.set(true);
            }
        }
    }

    /// Waits until every try going on now has ended and is recorded. On the way out this lets "may
    /// have been sent" be written.
    pub async fn settled(&self) {
        loop {
            let one = self.0.tries.borrow().values().next().cloned();
            let Some(one) = one else { break };
            let _ = one.await;
        }
    }

    // Typing

    /// Says that the user types, at most every [`TYPING_REFRESH_MS`], or that they stopped, if it
    /// said they did. Nobody hears it from someone whose request is not accepted, or against the
    /// user's settings (the phone's, once known) or a plugin.
    pub fn set_typing(&self, chat: &ConversationId, typing: bool) {
        let app = &self.0.app;
        let now = app.runtime.now();
        let last = self.0.typing.borrow().get(chat).copied();
        if typing {
            let allowed = app.privacy().send_typing_indicators
                && app.request_state(chat) == MessageRequestState::Accepted
                && self.0.pipeline.allows_typing(chat);
            if !allowed || last.is_some_and(|last| now - last < TYPING_REFRESH_MS) {
                return;
            }
            self.0.typing.borrow_mut().insert(chat.clone(), now);
        } else {
            if last.is_none() {
                return;
            }
            self.0.typing.borrow_mut().remove(chat);
        }
        let (app, chat) = (Rc::clone(app), chat.clone());
        let tell = async move {
            if let Err(error) = app.backend.set_typing(&chat, typing).await {
                log::debug!("a typing indicator was not sent: {error}");
            }
        };
        self.0.app.runtime.spawn(tell).detach();
    }

    /// Changes the disappearing-messages timer for everyone. The chat shows it, with its line, once
    /// the backend confirms. `false`: not possible, or failed.
    pub fn set_expire_timer(
        &self,
        chat: &ConversationId,
        seconds: u32,
    ) -> impl Future<Output = bool> + use<> {
        let (this, chat) = (self.clone(), chat.clone());
        self.run(async move {
            let app = &this.0.app;
            // The change is a message to everyone in the chat.
            if !app.can(Feature::ConversationSettings) || this.change_refusal(&chat).is_some() {
                return false;
            }
            let set = app.backend.set_expire_timer(&chat, seconds).await;
            set.inspect_err(|error| log::error!("changing a timer failed: {error}"))
                .is_ok()
        })
    }

    // Shared by the parts

    fn run<T: 'static, W: Future<Output = T> + 'static>(
        &self,
        work: W,
    ) -> impl Future<Output = T> + use<T, W> {
        self.0.app.runtime.see_through(work)
    }

    fn loaded(&self, chat: &ConversationId, id: &MessageId) -> Option<Rc<Message>> {
        let messages = self.0.app.stores.messages.get();
        messages.message(chat, id).cloned()
    }

    /// Changes the message where it shows: in the chat, and as its preview.
    fn change_shown(&self, chat: &ConversationId, id: &MessageId, change: impl Fn(&mut Message)) {
        let messages = &self.0.app.stores.messages;
        messages.update(|m| m.update(chat, id, &change));
        previews::follow(&self.0.app, chat, id, &change);
    }

    /// Answers with the message as it is stored then.
    fn change_stored(
        &self,
        id: &MessageId,
        change: impl FnOnce(&mut Message) + Send + 'static,
    ) -> LocalBoxFuture<'static, Result<Option<Message>>> {
        let id = id.clone();
        self.0.app.archive.run(move |h| {
            h.update(&id, |mut message| {
                change(&mut message);
                message
            })
        })
    }
}

/// How a poll shows before anyone has voted.
fn fresh_poll(poll: &OutgoingPoll) -> PollContent {
    PollContent {
        question: poll.question.clone(),
        options: poll.options.clone(),
        allow_multiple: poll.allow_multiple,
        ended: false,
        ended_at: None,
        votes: Vec::new(),
    }
}

/// Lines of the app's own are not messages anyone else has.
fn is_real(message: &Message) -> bool {
    message.kind == MessageKind::Normal && !message.id.is_pending()
}
