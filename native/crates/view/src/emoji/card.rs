//! An emoji someone else sent, and what taking it into the collection would do. It never replaces
//! another there, and nothing about it leaves this device.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use snowdrop_core::backend::{Feature, Media};
use snowdrop_core::error::ErrorKind;
use snowdrop_core::stores::custom_emoji::{
    CUSTOM_EMOJI_MAX_BYTES, CUSTOM_EMOJI_NAME_MAX, image_of,
};
use snowdrop_core::{Task, data_url};
use snowdrop_domain::ConversationId;
use snowdrop_domain::message::Attachment;
use snowdrop_domain::text::lowercase;

use super::{Collection, NotAnEmoji};

/// What there is to say about it, or to do with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardView {
    Loading,
    /// It did not come. It can be asked for again.
    Unavailable,
    Refused(NotAnEmoji),
    Add,
    /// Another one has its name: it can be added under this one, unless there is a problem with it.
    Rename {
        name: String,
        problem: Option<&'static str>,
    },
    /// The same picture is in the collection already, under this name.
    Have(String),
    Added(String),
}

/// Dropped, it no longer waits for the picture.
pub struct EmojiCard(Rc<Inner>);

struct Inner {
    own: Collection,
    chat: ConversationId,
    name: String,
    file: Attachment,
    state: RefCell<State>,
    /// What the user typed as its name.
    renamed: RefCell<Option<String>>,
    error: RefCell<Option<String>>,
    loading: RefCell<Option<Task>>,
    changed: Box<dyn Fn()>,
}

#[derive(Clone)]
enum State {
    Loading,
    Unavailable,
    Refused(NotAnEmoji),
    /// Its picture, as a `data:` URL.
    Here(Rc<str>),
    Added(Rc<str>, String),
}

impl fmt::Debug for EmojiCard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EmojiCard").finish_non_exhaustive()
    }
}

impl EmojiCard {
    /// `changed` is called for every change after this.
    pub fn new(
        own: &Collection,
        chat: &ConversationId,
        name: &str,
        file: &Attachment,
        changed: impl Fn() + 'static,
    ) -> Self {
        let inner = Rc::new(Inner {
            own: own.clone(),
            chat: chat.clone(),
            name: name.to_owned(),
            file: file.clone(),
            state: RefCell::new(State::Loading),
            renamed: RefCell::default(),
            error: RefCell::default(),
            loading: RefCell::default(),
            changed: Box::new(changed),
        });
        inner.load();
        Self(inner)
    }

    pub fn name(&self) -> &str {
        &self.0.name
    }

    pub fn picture(&self) -> Option<Media> {
        match &*self.0.state.borrow() {
            State::Here(image) | State::Added(image, _) => image_of(image),
            _ => None,
        }
    }

    pub fn view(&self) -> CardView {
        let this = &*self.0;
        let image = match &*this.state.borrow() {
            State::Loading => return CardView::Loading,
            State::Unavailable => return CardView::Unavailable,
            State::Refused(why) => return CardView::Refused(*why),
            State::Added(_, name) => return CardView::Added(name.clone()),
            State::Here(image) => Rc::clone(image),
        };
        if let Some(name) = this.own.name_of(&image) {
            return CardView::Have(name);
        }
        if !this.own.has(&this.name) {
            return CardView::Add;
        }
        let renamed = this.renamed.borrow().clone();
        let name = renamed.unwrap_or_else(|| this.free_name());
        CardView::Rename {
            problem: this.own.name_problem(&name),
            name,
        }
    }

    /// Why it was not added.
    pub fn error(&self) -> Option<String> {
        self.0.error.borrow().clone()
    }

    pub fn try_again(&self) {
        self.0.load();
        (self.0.changed)();
    }

    /// The user types another name for it.
    pub fn rename(&self, name: &str) {
        self.0.renamed.replace(Some(lowercase(name).into_owned()));
        self.0.error.take();
        (self.0.changed)();
    }

    pub fn add(&self) {
        let this = &self.0;
        let name = match self.view() {
            CardView::Add => this.name.clone(),
            CardView::Rename {
                name,
                problem: None,
            } => name,
            _ => return,
        };
        let State::Here(image) = this.state.borrow().clone() else {
            return;
        };
        let saved = this.own.save_image(&name, &image);
        this.error.replace(saved.clone().err());
        if saved.is_ok() {
            this.state.replace(State::Added(image, name));
        }
        (this.changed)();
    }
}

impl Inner {
    /// The first of `party_2`, `party_3` and so on that is not taken.
    fn free_name(&self) -> String {
        let mut names = (2..1000).map(|number| {
            let end = format!("_{number}");
            let room = CUSTOM_EMOJI_NAME_MAX - end.len();
            // Letters of one byte, or it would not be a name.
            let start = self.name.get(..room).unwrap_or(&self.name);
            format!("{start}{end}")
        });
        names.find(|name| !self.own.has(name)).unwrap_or_default()
    }

    fn load(self: &Rc<Self>) {
        // As large as it says it is, it is not even fetched.
        let largest = CUSTOM_EMOJI_MAX_BYTES as u64;
        if self.file.size.is_some_and(|size| size > largest) {
            self.state.replace(State::Refused(NotAnEmoji::TooLarge));
            return;
        }
        self.state.replace(State::Loading);
        let (this, own) = (Rc::downgrade(self), self.own.clone());
        let (chat, file) = (self.chat.clone(), self.file.clone());
        let work = async move {
            let state = match read(&own, &chat, &file).await {
                Ok(media) => match own.check(media).await {
                    Ok(image) => State::Here(image.into()),
                    Err(why) => State::Refused(why),
                },
                Err(state) => state,
            };
            if let Some(this) = this.upgrade() {
                this.state.replace(state);
                (this.changed)();
            }
        };
        let task = self.own.app().app().runtime.spawn(work);
        self.loading.replace(Some(task));
    }
}

async fn read(own: &Collection, chat: &ConversationId, file: &Attachment) -> Result<Media, State> {
    if let Some(enclosed) = file.url.as_deref().and_then(data_url::decode) {
        return Ok(enclosed);
    }
    let app = own.app().app();
    if !app.can(Feature::Attachments) {
        return Err(State::Unavailable);
    }
    app.remote_file(chat, file, false).await.map_err(|error| {
        if error.kind == ErrorKind::TooLarge {
            return State::Refused(NotAnEmoji::TooLarge);
        }
        log::warn!("a received emoji can't be read: {:?}", error.kind);
        State::Unavailable
    })
}
