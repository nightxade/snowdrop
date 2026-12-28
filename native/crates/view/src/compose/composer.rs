//! The composer of one chat: its draft, the message it answers, and sending.

use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_app::failures::of_sending;
use snowdrop_app::messages::OnMessage;
use snowdrop_core::backend::OutgoingPoll;
use snowdrop_core::error::{Error, Result};
use snowdrop_core::services::send::{DraftFormat, OutgoingDraft};
use snowdrop_core::stores::local::RecentSticker;
use snowdrop_core::stores::typing::describe_typers;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::{Emitter, Store, Subscription};
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::message::StickerContent;
use snowdrop_domain::text::trim;
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_plugins::{Said, parse_slash};

use super::link::Link;
use super::mentions::Written;
use super::quote::quote_of;
use super::recording::{Ended, Microphone, Outcome, Phase, Recorded, Recorder, Recording};
use super::staging::{Picked, StagedFile, StagedId, Staging, VOICE_ALONE};
use super::writing::Writing;
use crate::look::Look;

const REPLY_GONE: &str = "The message you were replying to is gone. Your reply was cancelled.";

const RECORDED_ENOUGH: &str = "Recording stopped at the one hour limit. Send it or cancel.";

const NO_POLLS: &str = "This connection can't send polls.";

/// What stands around the text.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Around {
    /// "Message @Mira", while there is no text.
    pub placeholder: String,
    pub answers: Option<Answers>,
    pub error: Option<String>,
    /// "Alex is typing…"
    pub typing: Option<String>,
}

/// The author of the message that is answered.
#[derive(Clone, PartialEq, Eq)]
pub struct Answers {
    pub name: String,
    /// A CSS colour. None for someone who is not known.
    pub color: Option<String>,
}

/// Quiet about whom.
impl fmt::Debug for Around {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Around").finish_non_exhaustive()
    }
}

impl fmt::Debug for Answers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Answers").finish_non_exhaustive()
    }
}

/// Where Escape leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Back {
    /// To the message that is being answered.
    ToAnswered(MessageId),
    ToNewest,
}

/// Dropped, the user is not typing any more. What was written stays with the chat.
pub struct Composer {
    pub around: Store<Around>,
    pub writing: Rc<Writing>,
    pub link: Rc<Link>,
    pub staging: Staging,
    /// Something was sent, or could not be: the end of the chat is where that shows.
    pub went: Emitter<()>,
    /// The voice note that is recorded.
    pub recording: Store<Recording>,
    inner: Rc<Inner>,
    _watching: Vec<Subscription>,
}

struct Inner {
    app: Rc<Snowdrop>,
    chat: ConversationId,
    writing: Rc<Writing>,
    link: Rc<Link>,
    staging: Staging,
    recorder: Recorder,
    error: Store<Option<String>>,
    went: Emitter<()>,
}

impl fmt::Debug for Composer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Composer").finish_non_exhaustive()
    }
}

impl Drop for Composer {
    fn drop(&mut self) {
        self.inner.app.send.set_typing(&self.inner.chat, false);
    }
}

impl Composer {
    pub fn new(
        app: &Rc<Snowdrop>,
        chat: ConversationId,
        order: Rc<TitleOrder>,
        staging: Staging,
        microphone: Rc<dyn Microphone>,
    ) -> Self {
        let written = {
            let local = app.stores.local.get();
            let text = local.draft(&chat).to_owned();
            Written::of(text, local.draft_mentions(&chat))
        };
        let writing = Rc::new(Writing::new(app, chat.clone(), order, written, true));
        let inner = Rc::new(Inner {
            app: Rc::clone(app),
            chat,
            link: Rc::new(Link::new(app, &writing)),
            staging: staging.clone(),
            recorder: Recorder::new(app.app().runtime.clone(), microphone),
            writing,
            error: Store::new(None),
            went: Emitter::default(),
        });
        inner.keep_answer_honest();
        let around = Store::new(inner.around());
        let watching = watch(&inner, &around);
        Self {
            around,
            writing: Rc::clone(&inner.writing),
            link: Rc::clone(&inner.link),
            staging,
            went: inner.went.clone(),
            recording: inner.recorder.now().clone(),
            inner,
            _watching: watching,
        }
    }

    // What the keys do

    pub fn cancel_answer(&self) {
        let ui = &self.inner.app.stores.ui;
        ui.update(|ui| ui.set_reply(&self.inner.chat, None, None));
    }

    /// The user goes back to the messages. With nothing written there is no answer any more, or, if
    /// there was none, nothing new.
    pub fn leave(&self) -> Back {
        let Inner { app, chat, .. } = &*self.inner;
        let is_empty = self.inner.is_empty();
        let answered = app
            .stores
            .ui
            .get()
            .reply(chat)
            .map(|reply| reply.to.clone());
        if let Some(answered) = answered {
            if is_empty {
                self.cancel_answer();
            }
            return Back::ToAnswered(answered);
        }
        if is_empty && self.inner.has_news() {
            app.act(Action::MarkRead(chat.clone()));
        }
        Back::ToNewest
    }

    pub fn is_recording(&self) -> bool {
        !self.inner.recorder.is_idle()
    }

    /// Opens the editor of the newest message that can still be edited, unless something is
    /// written here. Answers with which one that is.
    pub fn edit_last(&self) -> Option<MessageId> {
        let Inner { app, chat, .. } = &*self.inner;
        if !self.inner.is_empty() {
            return None;
        }
        let last = {
            let messages = app.stores.messages.get();
            let last = messages
                .window(chat)?
                .newest_where(|message| app.permissions(message).can_edit)?;
            last.id.clone()
        };
        app.act(Action::Message(chat.clone(), last.clone(), OnMessage::Edit));
        Some(last)
    }

    // Files

    /// Adds files to the message. Those that can't be sent are named instead.
    pub fn attach(&self, picked: Vec<Picked>) {
        if !self.inner.recorder.is_idle() {
            self.say(VOICE_ALONE);
        } else if let Some(why) = self.inner.staging.add(&self.inner.chat, picked) {
            self.say(why);
        }
    }

    pub fn detach(&self, id: StagedId) {
        self.inner.staging.remove(&self.inner.chat, id);
    }

    // Voice notes

    /// Starts to record, if there is nothing written that it would take the place of.
    pub fn record(&self) {
        let this = &self.inner;
        if !this.writing.is_empty() {
            return;
        }
        if this.staging.files(&this.chat).is_empty() {
            this.recorder.start();
        } else {
            self.say(VOICE_ALONE);
        }
    }

    /// There is nothing to send, so a voice note can be recorded.
    pub fn can_record(&self) -> bool {
        self.inner.is_empty() && self.inner.recorder.is_idle()
    }

    pub fn finish_recording(&self, outcome: Outcome) {
        self.inner.recorder.finish(outcome);
    }

    /// Keeps what is recorded. There is nothing yet while the microphone is waited for.
    pub fn stop_recording(&self) {
        let phase = self.inner.recorder.now().get().phase;
        if phase == Phase::Starting {
            self.cancel_recording();
        } else {
            self.finish_recording(Outcome::Keep);
        }
    }

    /// Throws away what is recorded.
    pub fn cancel_recording(&self) {
        self.inner.recorder.cancel();
    }

    // Sending

    pub fn say(&self, error: impl Into<String>) {
        self.inner.say(error);
    }

    /// Sends what is written. If it does not go out it comes back, unless something else was
    /// written meanwhile.
    pub fn send(&self) {
        let files = self.inner.staging.files(&self.inner.chat);
        self.inner.send(files);
    }

    /// Sends a sticker at once. The draft stays as it is; only the answer goes with it.
    pub fn send_sticker(&self, sticker: StickerContent) {
        let this = &self.inner;
        let Ok(answers) = this.take_answer() else {
            self.say(REPLY_GONE);
            return;
        };
        this.error.update(|error| *error = None);
        let sent = RecentSticker {
            pack_id: sticker.pack_id.clone(),
            sticker_id: sticker.sticker_id.into(),
            emoji: sticker.emoji.clone(),
        };
        let stores = &this.app.stores;
        stores.local.update(|local| local.note_sticker_sent(sent));
        let (chat, quote) = (this.chat.clone(), answers.as_deref().map(quote_of));
        this.deliver(
            "Could not send the sticker",
            |app| async move {
                app.send
                    .send_sticker(chat, sticker, quote)
                    .await
                    .map(|_| true)
            },
            |this| this.bring_back_answer(answers),
        );
    }

    /// Sends a poll at once. What is written and answered stays.
    pub fn send_poll(&self, poll: OutgoingPoll) {
        let this = &self.inner;
        this.error.update(|error| *error = None);
        let chat = this.chat.clone();
        this.deliver(
            "Could not send the poll",
            |app| async move {
                let sent = app.send.send_poll(chat, poll).await?;
                sent.map(|_| true).ok_or_else(|| Error::refused(NO_POLLS))
            },
            |_| {},
        );
    }
}

fn watch(inner: &Rc<Inner>, around: &Store<Around>) -> Vec<Subscription> {
    let stores = &inner.app.stores;
    let draws = || {
        let (this, around) = (Rc::downgrade(inner), around.clone());
        move || {
            let Some(this) = this.upgrade() else { return };
            let now = this.around();
            let changed = *around.get() != now;
            if changed {
                around.update(|around| *around = now);
            }
        }
    };
    let this = Rc::downgrade(inner);
    let drafts = stores.local.subscribe(move || {
        if let Some(this) = this.upgrade() {
            this.adopt();
        }
    });
    let checks = || {
        let this = Rc::downgrade(inner);
        move || {
            if let Some(this) = this.upgrade() {
                this.keep_answer_honest();
            }
        }
    };
    let this = Rc::downgrade(inner);
    let written = inner.writing.changed.subscribe(move |()| {
        if let Some(this) = this.upgrade() {
            this.changed();
        }
    });
    let this = Rc::downgrade(inner);
    let recorded = inner.recorder.ended().subscribe(move |ended| {
        if let Some(this) = this.upgrade() {
            this.recorded(ended);
        }
    });
    vec![
        drafts,
        recorded,
        written,
        stores.messages.subscribe(checks()),
        stores.ui.subscribe(checks()),
        stores.ui.subscribe(draws()),
        stores.conversations.subscribe(draws()),
        stores.contacts.subscribe(draws()),
        stores.typing.subscribe(draws()),
        inner.error.subscribe(draws()),
    ]
}

impl Inner {
    /// Sends what is written, with these files.
    fn send(self: &Rc<Self>, files: Rc<[StagedFile]>) {
        let (text, mentions) = self.writing.outgoing();
        let text = trim(&text);
        if text.is_empty() && files.is_empty() {
            return;
        }
        let said = parse_slash(text).filter(|_| files.is_empty());
        let said = said.and_then(|(name, rest)| {
            let command = self.app.plugins.slots.find_slash(&name)?;
            Some((command.run)(rest))
        });
        let (text, format) = match said {
            Some(Said::Send(text)) => (text, Some(DraftFormat::Markdown)),
            Some(Said::Wrong(why)) => return self.say(why),
            None => (text.to_owned(), None),
        };
        let Ok(answers) = self.take_answer() else {
            // One that was just recorded is nowhere else.
            self.staging.put_back(&self.chat, &files);
            self.say(REPLY_GONE);
            return;
        };
        self.staging.clear(&self.chat);
        let draft = OutgoingDraft {
            mentions,
            files: files.iter().map(|staged| staged.file.clone()).collect(),
            quote: answers.as_deref().map(quote_of),
            // Before the text goes, and the preview with it.
            preview: self.link.found(),
            format,
            ..OutgoingDraft::text(self.chat.clone(), text)
        };
        let before = self.writing.replace(Written::default());
        self.store_draft();
        self.error.update(|error| *error = None);
        self.app.send.set_typing(&self.chat, false);

        let staging = self.staging.clone();
        self.deliver(
            "Could not send the message",
            // A message that failed is in the chat, where it can be sent again.
            |app| async move { Ok(app.send.send(draft).await?.is_some()) },
            move |this| {
                this.bring_back(&before);
                this.bring_back_answer(answers);
                staging.put_back(&this.chat, &files);
            },
        );
    }

    fn say(&self, error: impl Into<String>) {
        self.error.update(|e| *e = Some(error.into()));
    }

    fn recorded(self: &Rc<Self>, ended: &Ended) {
        let voice = |recorded: &Recorded| self.staging.voice_note(recorded);
        match ended {
            Ended::Recorded(recorded, Outcome::Send) => self.send([voice(recorded)].into()),
            Ended::Recorded(recorded, Outcome::Keep) => {
                self.staging.keep(&self.chat, voice(recorded));
            }
            Ended::Full(recorded) => {
                self.staging.keep(&self.chat, voice(recorded));
                self.say(RECORDED_ENOUGH);
            }
            Ended::Failed(why) => self.say(why.says()),
        }
    }

    /// Sends in the present of the chat. `back` runs if no message came of it.
    fn deliver<F>(
        self: &Rc<Self>,
        fallback: &'static str,
        begin: impl FnOnce(Rc<Snowdrop>) -> F + 'static,
        back: impl FnOnce(&Self) + 'static,
    ) where
        F: Future<Output = Result<bool>>,
    {
        let this = Rc::clone(self);
        let sending = async move {
            this.show_present().await;
            let sent = begin(Rc::clone(&this.app)).await;
            this.went.emit(&());
            if let Err(error) = &sent {
                log::warn!("nothing was sent: {:?}", error.kind);
                let words = of_sending(error, fallback);
                this.error.update(|error| *error = Some(words));
            }
            if !matches!(sent, Ok(true)) {
                back(&this);
            }
        };
        self.app.app().runtime.spawn(sending).detach();
    }

    /// Something here is unread, or marked as that.
    fn has_news(&self) -> bool {
        let stores = &self.app.stores;
        let local = stores.local.get();
        let is_marked = local
            .conversation(&self.chat)
            .is_some_and(|chat| chat.marked_unread);
        is_marked || stores.conversations.get().unread(&self.chat).count > 0
    }

    /// There is nothing to send.
    fn is_empty(&self) -> bool {
        self.writing.is_empty() && self.staging.files(&self.chat).is_empty()
    }

    fn around(&self) -> Around {
        let look = Look::at(&self.app.app().runtime, &self.app.stores, &self.app.spaces);
        let chat = look.conversations.get(&self.chat);
        let title = chat.map_or("", |chat| chat.title.as_str());
        let is_group = chat.is_some_and(|chat| chat.kind == ConversationKind::Group);
        let at = if is_group { '#' } else { '@' };
        let mut others = look.typing.who(&self.chat);
        others.retain(|who| Some(who) != look.session.self_id());
        let first = |who| look.name(who).split(' ').next().unwrap_or_default();
        let ui = self.app.stores.ui.get();
        Around {
            placeholder: format!("Message {at}{title}"),
            answers: ui.reply(&self.chat).map(|reply| {
                let live = self.app.message(&self.chat, &reply.to);
                let author = live.or_else(|| reply.source.clone());
                let author = author.map(|message| message.author_id.clone());
                let author = author.as_ref();
                let contact = author.and_then(|author| look.contacts.get(author));
                Answers {
                    name: author.map_or("Unknown contact".to_owned(), |author| {
                        look.contacts.display_name(author).to_owned()
                    }),
                    color: contact.map(|contact| contact.color.clone()),
                }
            }),
            error: self.error.get().clone(),
            typing: describe_typers(&others.iter().map(first).collect::<Vec<_>>()),
        }
    }

    // The draft

    fn changed(&self) {
        let had_error = self.error.get().is_some();
        if had_error {
            self.error.update(|error| *error = None);
        }
        self.store_draft();
        let is_typing = !trim(&self.writing.text()).is_empty();
        self.app.send.set_typing(&self.chat, is_typing);
    }

    fn store_draft(&self) {
        let (text, mentions) = (self.writing.text(), self.writing.kept());
        self.app.stores.local.update(|local| {
            local.set_draft(&self.chat, &text);
            local.set_draft_mentions(&self.chat, &mentions);
        });
    }

    /// The draft that is kept is the one that counts: a message that did not go out may have come
    /// back there after the chat was opened anew.
    fn adopt(&self) {
        let written = {
            let local = self.app.stores.local.get();
            let kept = local.draft(&self.chat);
            // Blanks alone are not kept.
            if kept == self.writing.text() || kept.is_empty() {
                return;
            }
            Written::of(kept.to_owned(), local.draft_mentions(&self.chat))
        };
        self.writing.replace(written);
    }

    fn bring_back(&self, written: &Written) {
        let local = &self.app.stores.local;
        let is_free = local.get().draft(&self.chat).is_empty();
        if is_free {
            local.update(|local| {
                local.set_draft(&self.chat, written.text());
                local.set_draft_mentions(&self.chat, &written.kept());
            });
        }
    }

    fn bring_back_answer(&self, answers: Option<Rc<Message>>) {
        let ui = &self.app.stores.ui;
        let answers = answers.filter(|_| ui.get().reply(&self.chat).is_none());
        if let Some(message) = answers {
            let to = Some(message.id.clone());
            ui.update(|ui| ui.set_reply(&self.chat, to, Some(message)));
        }
    }

    // The answer

    fn is_deleted(&self, id: &MessageId) -> bool {
        let messages = self.app.stores.messages.get();
        let live = messages.message(&self.chat, id);
        messages.gone().contains(id) || live.is_some_and(|live| live.deleted)
    }

    /// The answer is this message's from now on. An error if there is nothing left to answer.
    fn take_answer(&self) -> std::result::Result<Option<Rc<Message>>, ()> {
        let ui = &self.app.stores.ui;
        let Some(reply) = ui.get().reply(&self.chat).cloned() else {
            return Ok(None);
        };
        // As it is now, or as it was seen last if it is not loaded any more.
        let live = self.app.message(&self.chat, &reply.to).or(reply.source);
        let answered = live.filter(|_| !self.is_deleted(&reply.to));
        ui.update(|ui| ui.set_reply(&self.chat, None, None));
        answered.map(Some).ok_or(())
    }

    /// Remembers the message as it changes, and gives up the answer once it is deleted.
    fn keep_answer_honest(&self) {
        let ui = &self.app.stores.ui;
        let Some(reply) = ui.get().reply(&self.chat).cloned() else {
            return;
        };
        if self.is_deleted(&reply.to) {
            ui.update(|ui| ui.set_reply(&self.chat, None, None));
            return;
        }
        let Some(live) = self.app.message(&self.chat, &reply.to) else {
            return;
        };
        let is_known = reply.source.is_some_and(|seen| Rc::ptr_eq(&seen, &live));
        if live.id == reply.to && !is_known {
            ui.update(|ui| ui.set_reply(&self.chat, Some(reply.to), Some(live)));
        }
    }

    /// What is sent only shows at the end of the chat.
    async fn show_present(&self) {
        let is_elsewhere = {
            let messages = self.app.stores.messages.get();
            let window = messages.window(&self.chat);
            window.is_some_and(|window| !window.at_present)
        };
        if is_elsewhere {
            self.app.history.jump_to_present(&self.chat).await;
        }
    }
}
