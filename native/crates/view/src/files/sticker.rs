//! The picture of a sticker: from its pack, or else the copy the history kept.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, Media};
use snowdrop_core::error::{Error, ErrorKind, Result};
use snowdrop_core::{Task, data_url};
use snowdrop_domain::Message;
use snowdrop_domain::ids::ConversationId;
use snowdrop_domain::message::StickerContent;

use super::fetch::Key;
use super::{Files, is_held};
use crate::look::Look;

/// A sticker as a message has it.
#[derive(Clone, PartialEq, Eq)]
pub struct Sticker {
    pub chat: ConversationId,
    pub content: StickerContent,
    /// It is someone else's, in a message request or a blocked chat.
    pub held: bool,
}

/// Quiet about which.
impl fmt::Debug for Sticker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sticker").finish_non_exhaustive()
    }
}

/// What there is of its picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StickerState {
    /// Someone else's that the user has not let in.
    Held,
    Loading,
    Ready(Media),
    /// It can't be had, or can't be shown.
    Missing,
}

impl Sticker {
    pub(crate) fn of(look: &Look<'_>, message: &Message) -> Option<Self> {
        let content = message.sticker.as_ref().filter(|_| !message.deleted)?;
        Some(Self {
            chat: message.conversation_id.clone(),
            content: content.clone(),
            held: is_held(look, &message.conversation_id, &message.author_id),
        })
    }

    pub fn emoji(&self) -> Option<&str> {
        let emoji = self.content.emoji.as_deref();
        emoji.filter(|emoji| !emoji.is_empty())
    }

    /// What a screen reader calls it.
    pub fn label(&self) -> String {
        sticker_label(self.emoji().unwrap_or_default())
    }

    /// The same as the name of the button that opens its pack.
    pub fn button_label(&self) -> String {
        format!("{}, view sticker pack", self.label())
    }

    fn key(&self) -> Key {
        let StickerContent {
            pack_id,
            sticker_id,
            ..
        } = &self.content;
        (self.chat.clone(), format!("{pack_id}\0{sticker_id}"))
    }
}

/// "🐢 sticker"; the emoji is the one its author gave it, or none.
pub fn sticker_label(emoji: &str) -> String {
    if emoji.is_empty() {
        "Sticker".to_owned()
    } else {
        format!("{emoji} sticker")
    }
}

/// A sticker on show. Dropped, it stops waiting for its picture.
pub struct StickerPicture(Rc<Inner>);

struct Inner {
    files: Files,
    sticker: Sticker,
    held: Cell<bool>,
    state: RefCell<StickerState>,
    loading: RefCell<Option<Task>>,
    changed: Box<dyn Fn()>,
}

impl fmt::Debug for StickerPicture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.0.state.borrow();
        f.debug_tuple("StickerPicture").field(&state).finish()
    }
}

impl Files {
    /// `changed` is called for every change after this.
    pub fn sticker(&self, sticker: &Sticker, changed: impl Fn() + 'static) -> StickerPicture {
        let inner = Rc::new(Inner {
            files: self.clone(),
            sticker: sticker.clone(),
            held: Cell::new(sticker.held),
            state: RefCell::new(StickerState::Loading),
            loading: RefCell::default(),
            changed: Box::new(changed),
        });
        let state = inner.begin();
        inner.state.replace(state);
        StickerPicture(inner)
    }
}

impl StickerPicture {
    pub fn state(&self) -> StickerState {
        self.0.state.borrow().clone()
    }

    /// The user wants to see one that is held.
    pub fn let_in(&self) {
        self.0.files.let_in(self.0.sticker.key());
        self.0.set(self.0.begin());
    }

    /// Whether it is someone else's that waits for the user.
    pub fn set_held(&self, held: bool) {
        if self.0.held.replace(held) != held && !self.0.is_let_in() {
            self.0.loading.take();
            self.0.set(self.0.begin());
        }
    }

    /// The bytes that are here can't be shown.
    pub fn is_unreadable(&self) {
        self.0.set(StickerState::Missing);
    }
}

impl Inner {
    fn is_let_in(&self) -> bool {
        self.files.is_let_in(&self.sticker.key())
    }

    fn set(&self, state: StickerState) {
        let before = self.state.replace(state);
        let same = before == *self.state.borrow();
        if !same {
            (self.changed)();
        }
    }

    /// The first state, with the work for it under way.
    fn begin(self: &Rc<Self>) -> StickerState {
        if self.held.get() && !self.is_let_in() {
            return StickerState::Held;
        }
        if let Some(url) = &self.sticker.content.url {
            return data_url::decode(url).map_or(StickerState::Missing, StickerState::Ready);
        }
        let app = Rc::clone(self.files.app());
        let sticker = self.sticker.clone();
        let this = Rc::downgrade(self);
        let work = async move {
            let fetched = fetch(&app, &sticker).await;
            if let Some(this) = this.upgrade() {
                this.set(match fetched {
                    Ok(media) => StickerState::Ready(media),
                    Err(error) => {
                        log::warn!("a sticker can't be fetched: {:?}", error.kind);
                        StickerState::Missing
                    }
                });
            }
        };
        let task = self.files.app().app().runtime.spawn(work);
        self.loading.replace(Some(task));
        StickerState::Loading
    }
}

/// From its pack, or else the copy that the history kept of it.
async fn fetch(app: &Snowdrop, sticker: &Sticker) -> Result<Media> {
    let app = app.app();
    let mut failed = Error::new(ErrorKind::Unsupported, "no way to get stickers");
    if app.can(Feature::StickerImages) {
        match app.remote_sticker(&sticker.content).await {
            Ok(media) => return Ok(media),
            Err(error) => failed = error,
        }
    }
    match &sticker.content.backup_attachment {
        Some(copy) if app.can(Feature::Attachments) => {
            app.remote_file(&sticker.chat, copy, false).await
        }
        _ => Err(failed),
    }
}
