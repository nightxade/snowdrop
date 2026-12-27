//! One file being shown: where its bytes come from, and what happens when they do not.
//!
//! Someone else's file in a message request is not fetched, decoded or shown until the user
//! accepts, or asks for that one. The phone is only ever asked for a lost file when the user says
//! so: it uploads the file again and shows a notification, and an old chat has dozens of them.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::future::pending;
use std::rc::{Rc, Weak};
use std::time::Duration;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, Media, MessageRef};
use snowdrop_core::error::{Error, ErrorKind, Result};
use snowdrop_core::stores::session::{BackfillStatus, MessageKey};
use snowdrop_core::turns::{Next, Turns};
use snowdrop_core::{Subscription, Task, Timer, data_url};
use snowdrop_domain::ids::ConversationId;
use snowdrop_domain::message::Attachment;

use super::words::{Failure, Offer, title};
use super::{Attached, FileSays, is_held};
use crate::look::Look;

/// A phone that has not answered by then will not.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(120);

/// Requests to the phone that may wait for an answer at once. The others go out as those end.
const ASKED_AT_ONCE: usize = 3;

/// What there is of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileState {
    /// Someone else's that the user has not let in.
    Held,
    Loading,
    /// The phone was asked for it.
    FromPhone,
    Ready(Media),
    Failed(Failure),
    /// Nothing here can fetch it.
    Unavailable,
}

/// What the user lets in: a file or a sticker, in one chat.
pub(super) type Key = (ConversationId, String);

/// What the files on show have in common. Cheap to clone.
#[derive(Clone)]
pub struct Files(Rc<Shared>);

struct Shared {
    app: Rc<Snowdrop>,
    /// Let in one by one, until the app is closed.
    let_in: RefCell<HashSet<Key>>,
    asking: Rc<Turns>,
}

impl fmt::Debug for Files {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Files").finish_non_exhaustive()
    }
}

/// A file on show. Dropped, it stops waiting for its bytes.
pub struct File(Rc<Inner>);

struct Inner {
    files: Files,
    chat: ConversationId,
    message: MessageRef,
    file: RefCell<Attachment>,
    /// All of its message's: the phone answers for the whole message.
    ids: Vec<String>,
    held: Cell<bool>,
    state: RefCell<FileState>,
    loading: RefCell<Option<Task>>,
    asking: RefCell<Option<Asking>>,
    /// Bytes that are no picture were fetched again by themselves once.
    tried_again: Cell<bool>,
    /// The original is wanted, not a smaller one.
    whole: bool,
    shows_original: Cell<bool>,
    changed: Box<dyn Fn()>,
}

/// A question to the phone. It keeps its turn until `task` is dropped.
struct Asking {
    task: Option<Task>,
    late: Option<Timer>,
    _answer: Subscription,
}

impl fmt::Debug for File {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("File").field(&self.0.state.borrow()).finish()
    }
}

impl Files {
    pub fn new(app: Rc<Snowdrop>) -> Self {
        Self(Rc::new(Shared {
            app,
            let_in: RefCell::default(),
            asking: Turns::new(ASKED_AT_ONCE, Next::First),
        }))
    }

    pub(crate) fn app(&self) -> &Rc<Snowdrop> {
        &self.0.app
    }

    pub(super) fn is_let_in(&self, key: &Key) -> bool {
        self.0.let_in.borrow().contains(key)
    }

    pub(super) fn let_in(&self, key: Key) {
        self.0.let_in.borrow_mut().insert(key);
    }

    /// Whether the user let a file in: it is their own, of a chat they accepted, or one they
    /// asked for.
    pub(crate) fn may_fetch(
        &self,
        chat: &ConversationId,
        message: &MessageRef,
        file: &Attachment,
    ) -> bool {
        let app = &self.0.app;
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        !is_held(&look, chat, &message.author) || self.is_let_in(&(chat.clone(), file.id.clone()))
    }

    /// The bytes of a file that is not on show.
    pub(crate) async fn bytes_of(&self, chat: &ConversationId, file: &Attachment) -> Option<Media> {
        let enclosed = file.url.as_deref().and_then(data_url::decode);
        if enclosed.is_some() {
            return enclosed;
        }
        match fetch(&self.0.app, chat, file, false).await {
            Ok(media) => Some(media),
            Err(error) => {
                log::warn!("a file can't be fetched: {:?}", error.kind);
                None
            }
        }
    }

    /// An own picture as it was sent, if that was kept.
    pub(crate) async fn original_of(&self, file: &Attachment) -> Option<Media> {
        original(&self.0.app, file).await
    }

    /// Starts to show one of `all`'s files. `changed` is called whenever its state is another.
    pub fn show(&self, all: &Attached, file: &Attachment, changed: impl Fn() + 'static) -> File {
        self.begin(all, file, false, changed)
    }

    /// The same for a file that is looked at by itself. An own picture is shown as it was sent,
    /// once that is read; until then, and if it can't be, the smaller one that is in the chat.
    pub fn show_whole(
        &self,
        all: &Attached,
        file: &Attachment,
        changed: impl Fn() + 'static,
    ) -> File {
        self.begin(all, file, true, changed)
    }

    fn begin(
        &self,
        all: &Attached,
        file: &Attachment,
        whole: bool,
        changed: impl Fn() + 'static,
    ) -> File {
        let inner = Rc::new(Inner {
            files: self.clone(),
            chat: all.chat.clone(),
            message: all.message.clone(),
            file: RefCell::new(file.clone()),
            ids: all.files.iter().map(|file| file.id.clone()).collect(),
            held: Cell::new(all.held),
            state: RefCell::new(FileState::Loading),
            loading: RefCell::default(),
            asking: RefCell::default(),
            tried_again: Cell::new(false),
            whole,
            shows_original: Cell::new(false),
            changed: Box::new(changed),
        });
        let state = inner.begin();
        inner.state.replace(state);
        File(inner)
    }
}

impl File {
    pub fn state(&self) -> FileState {
        self.0.state.borrow().clone()
    }

    /// The bytes, if they are here.
    pub fn media(&self) -> Option<Media> {
        match &*self.0.state.borrow() {
            FileState::Ready(media) => Some(media.clone()),
            _ => None,
        }
    }

    /// What it is called.
    pub fn title(&self) -> String {
        title(&self.0.file.borrow()).to_owned()
    }

    pub fn offer(&self) -> Option<Offer> {
        match &*self.0.state.borrow() {
            FileState::Held => Some(Offer::Download),
            FileState::Failed(why) if why.is_gone() && self.0.phone_can_be_asked() => {
                Some(Offer::FromPhone)
            }
            FileState::Failed(why) if why.can_retry() => Some(Offer::Retry),
            _ => None,
        }
    }

    /// Does what [`File::offer`] says.
    pub fn accept(&self) {
        let this = &self.0;
        let state = self.state();
        match (self.offer(), state) {
            (Some(Offer::Download), _) => {
                this.files.let_in(this.key());
                let state = this.begin();
                this.set(state);
            }
            (Some(Offer::FromPhone), _) => this.ask_phone(),
            (Some(Offer::Retry), FileState::Failed(why)) => {
                if why.is_phones() && this.phone_can_be_asked() {
                    this.ask_phone();
                } else if let Some(media) = this.enclosed() {
                    this.set(FileState::Ready(media));
                } else {
                    this.load(true);
                }
            }
            _ => {}
        }
    }

    /// The bytes that are here can't be shown.
    pub fn is_unreadable(&self) {
        let this = &self.0;
        if this.shows_original.replace(false)
            && let Some(media) = this.enclosed()
        {
            this.set(FileState::Ready(media));
            return;
        }
        // Perhaps only this copy is bad. Once: another bad one is what there is.
        let again = this.enclosed().is_none() && !this.tried_again.replace(true);
        if again {
            this.load(true);
        } else {
            this.fail(Failure::Unreadable);
        }
    }

    /// Whether it is someone else's that waits for the user.
    pub fn set_held(&self, held: bool) {
        if self.0.held.replace(held) != held && !self.0.is_let_in() {
            self.0.loading.take();
            self.0.asking.take();
            let state = self.0.begin();
            self.0.set(state);
        }
    }

    /// The message went out: the file is the same, and is known by another name.
    pub fn is_sent_as(&self, file: &Attachment) {
        self.0.file.replace(file.clone());
    }

    pub fn tile(&self, pending: bool) -> FileSays {
        let state = self.0.state.borrow();
        FileSays::tile(&self.0.file.borrow(), &state, self.offer(), pending)
    }

    pub fn card(&self, pending: bool) -> FileSays {
        let state = self.0.state.borrow();
        FileSays::card(&self.0.file.borrow(), &state, self.offer(), pending)
    }
}

impl Inner {
    fn app(&self) -> &Snowdrop {
        &self.files.0.app
    }

    fn key(&self) -> Key {
        (self.chat.clone(), self.file.borrow().id.clone())
    }

    fn is_let_in(&self) -> bool {
        self.files.is_let_in(&self.key())
    }

    fn phone_can_be_asked(&self) -> bool {
        self.app().app().can(Feature::AttachmentBackfill)
    }

    /// The bytes that came with the message itself.
    fn enclosed(&self) -> Option<Media> {
        let file = self.file.borrow();
        file.url.as_deref().and_then(data_url::decode)
    }

    fn set(&self, state: FileState) {
        let before = self.state.replace(state);
        let same = before == *self.state.borrow();
        if !same {
            (self.changed)();
        }
    }

    fn fail(&self, why: Failure) {
        log::warn!("a file can't be shown: {why:?}");
        self.set(FileState::Failed(why));
    }

    /// The first state, with the work for it under way.
    fn begin(self: &Rc<Self>) -> FileState {
        if self.held.get() && !self.is_let_in() {
            return FileState::Held;
        }
        if let Some(media) = self.enclosed() {
            if self.whole && self.file.borrow().original {
                self.start_original();
            }
            return FileState::Ready(media);
        }
        let app = self.app();
        let file = self.file.borrow();
        let own = app.send.local_file(&file.id);
        if own.is_none() && !file.original && !app.app().can(Feature::Attachments) {
            return FileState::Unavailable;
        }
        self.start(false);
        FileState::Loading
    }

    fn load(self: &Rc<Self>, fresh: bool) {
        self.start(fresh);
        self.set(FileState::Loading);
    }

    /// `fresh`: not from a cache, whose copy may be the bad one.
    fn start(self: &Rc<Self>, fresh: bool) {
        let this = Rc::downgrade(self);
        let (app, chat) = (Rc::clone(&self.files.0.app), self.chat.clone());
        let file = self.file.borrow().clone();
        let work = async move {
            let fetched = fetch(&app, &chat, &file, fresh).await;
            if let Some(this) = this.upgrade() {
                match fetched {
                    Ok(media) => this.set(FileState::Ready(media)),
                    Err(error) => this.fail(Failure::of(&error)),
                }
            }
        };
        let task = self.app().app().runtime.spawn(work);
        self.loading.replace(Some(task));
    }

    /// Puts the original in the place of the smaller one that came with the message.
    fn start_original(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        let app = Rc::clone(&self.files.0.app);
        let file = self.file.borrow().clone();
        let work = async move {
            if let Some(media) = original(&app, &file).await
                && let Some(this) = this.upgrade()
            {
                this.shows_original.set(true);
                this.set(FileState::Ready(media));
            }
        };
        let task = self.app().app().runtime.spawn(work);
        self.loading.replace(Some(task));
    }

    /// The only place from which the phone is asked, and only because the user said so.
    fn ask_phone(self: &Rc<Self>) {
        // An earlier question gives up its turn first.
        self.asking.take();
        let app = self.app().app();
        let key: MessageKey = (self.message.author.clone(), self.message.sent_at);
        let asked = format!("{}\0{}", key.0, key.1);
        let now = app.runtime.now();
        app.stores
            .local
            .update(|l| l.mark_backfill_requested(&asked, now));
        // An answer from before is not one to this question.
        app.stores.session.update(|s| s.backfills.remove(&key));

        let this = Rc::downgrade(self);
        let answer = app.stores.session.watch(
            move |s| s.backfills.get(&key).map(|b| b.status),
            move |answer| {
                if let Some(this) = this.upgrade() {
                    this.answered(*answer);
                }
            },
        );
        let this = Rc::downgrade(self);
        let late = app.runtime.after(ANSWER_WITHIN, move || {
            if let Some(this) = this.upgrade() {
                this.give_up(Failure::PhoneIsSilent);
            }
        });
        let task = app.runtime.spawn(ask(
            Rc::downgrade(self),
            Rc::clone(&self.files.0.app),
            Rc::clone(&self.files.0.asking),
        ));
        self.asking.replace(Some(Asking {
            task: Some(task),
            late: Some(late),
            _answer: answer,
        }));
        self.set(FileState::FromPhone);
    }

    fn give_up(&self, why: Failure) {
        self.asking.take();
        self.fail(why);
    }

    fn answered(self: &Rc<Self>, answer: Option<BackfillStatus>) {
        match answer {
            Some(BackfillStatus::Ready) => {
                self.asking.take();
                self.load(true);
            }
            Some(BackfillStatus::Failed) => {
                // It goes on listening: the phone may find it after all.
                if let Some(asking) = &mut *self.asking.borrow_mut() {
                    asking.task.take();
                    asking.late.take();
                }
                self.fail(Failure::PhoneHasNone);
            }
            Some(BackfillStatus::Pending) | None => {}
        }
    }
}

/// Asks when it is this one's turn, and then keeps the turn.
async fn ask(this: Weak<Inner>, app: Rc<Snowdrop>, turns: Rc<Turns>) {
    let turn = turns.take().await;
    let Some((chat, message, ids)) = this.upgrade().map(|this| {
        let Inner {
            chat, message, ids, ..
        } = &*this;
        (chat.clone(), message.clone(), ids.clone())
    }) else {
        return;
    };
    let asked = app
        .app()
        .backend
        .request_backfill(&chat, &message, &ids)
        .await;
    if let Err(error) = asked {
        log::warn!("the phone was not asked for a file: {error}");
        drop(turn);
        if let Some(this) = this.upgrade() {
            this.give_up(Failure::NotAsked);
        }
        return;
    }
    pending::<()>().await;
    drop(turn);
}

/// The user's own files are here; the others come from the backend.
async fn fetch(
    app: &Snowdrop,
    chat: &ConversationId,
    file: &Attachment,
    fresh: bool,
) -> Result<Media> {
    let own = |bytes| Media {
        content_type: file.content_type.clone(),
        bytes,
    };
    if let Some(local) = app.send.local_file(&file.id) {
        match local.data.load().await {
            Ok(bytes) => return Ok(own(bytes)),
            Err(error) => log::warn!("a file being sent can't be read: {}", error.kind()),
        }
    }
    if let Some(media) = original(app, file).await {
        return Ok(media);
    }
    if !app.app().can(Feature::Attachments) {
        return Err(Error::new(ErrorKind::Unsupported, "no copy"));
    }
    app.app().remote_file(chat, file, fresh).await
}

/// The copy that was kept of an own file when it was sent.
async fn original(app: &Snowdrop, file: &Attachment) -> Option<Media> {
    if !file.original {
        return None;
    }
    let id = file.id.clone();
    match app.app().archive.run(move |h| h.read_sent_media(&id)).await {
        Ok(kept) => kept.map(|bytes| Media {
            content_type: file.content_type.clone(),
            bytes: bytes.into(),
        }),
        Err(error) => {
            log::warn!("the kept copy of a sent file can't be read: {error}");
            None
        }
    }
}
