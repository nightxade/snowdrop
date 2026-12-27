//! The pictures of the custom emoji in the text of a message.
//!
//! The user's own messages have the pictures they were sent with, whatever became of the
//! collection since. Other people's have only those that came with that message, never the
//! collection's: it says nothing about what the sender meant.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use snowdrop_core::Task;
use snowdrop_core::backend::{Media, MessageRef};
use snowdrop_core::stores::custom_emoji::{EmojiBody, extract_names, image_of};
use snowdrop_domain::message::RangeKind;
use snowdrop_domain::{BodyRange, ContactId, Message};

use super::{Attached, File, Files, is_held};
use crate::body::{Body, Drawing};
use crate::look::Look;

/// The text of a message as it is without pictures, and what is needed to put them into it.
#[derive(Clone, PartialEq, Eq)]
pub struct Written {
    pub plain: Body,
    pub emoji: Option<EmojiText>,
    /// A word to underline wherever it is, in any case.
    pub found: Option<Rc<str>>,
}

/// A text with names of emoji that have a picture.
#[derive(Clone, PartialEq, Eq)]
pub struct EmojiText {
    body: Rc<str>,
    ranges: Rc<[BodyRange]>,
    mentioned: HashMap<ContactId, String>,
    links: bool,
    sources: Vec<(String, Source)>,
}

#[derive(Clone, PartialEq, Eq)]
enum Source {
    /// The one in the collection, as a `data:` URL.
    Collection(Rc<str>),
    /// Of an own message, by the key it was kept under when that was sent.
    Kept(String),
    Delivered(Attached),
}

impl Written {
    pub(crate) fn of(look: &Look<'_>, message: &Message, links: bool) -> Self {
        let name_of = |id: &ContactId| look.contacts.display_name(id).to_owned();
        let drawing = Drawing {
            name_of: &name_of,
            has_emoji: &|_| false,
            links,
        };
        let sources = sources(look, message);
        Self {
            plain: Body::new(&message.body, &message.ranges, &drawing),
            emoji: (!sources.is_empty()).then(|| EmojiText {
                body: message.body.as_str().into(),
                ranges: message.ranges.as_slice().into(),
                mentioned: message
                    .ranges
                    .iter()
                    .filter_map(|range| match &range.kind {
                        RangeKind::Mention(who) => Some((who.clone(), name_of(who))),
                        RangeKind::Style(_) => None,
                    })
                    .collect(),
                links,
                sources,
            }),
            found: None,
        }
    }
}

fn sources(look: &Look<'_>, message: &Message) -> Vec<(String, Source)> {
    let own = look.session.self_id() == Some(&message.author_id);
    let names = extract_names(&message.body).into_iter();
    let found: HashMap<&str, Source> = match (own, &message.sent_emoji, &message.custom_emoji) {
        (true, Some(sent), _) => {
            let kept = sent.iter().rev();
            kept.map(|e| (&*e.name, Source::Kept(e.image.clone())))
                .collect()
        }
        (true, None, _) => {
            let all = look.local.custom_emoji().iter();
            all.filter_map(|e| match e.body() {
                EmojiBody::Image(url) => Some((e.name(), Source::Collection(Rc::clone(url)))),
                EmojiBody::Text(_) => None,
            })
            .collect()
        }
        (false, _, delivered) => {
            let held = is_held(look, &message.conversation_id, &message.author_id);
            let delivered = delivered.iter().flatten().rev();
            delivered
                .map(|e| {
                    let picture = Attached {
                        chat: message.conversation_id.clone(),
                        message: MessageRef::to(message),
                        files: [e.attachment.clone()].into(),
                        pending: false,
                        held,
                    };
                    (&*e.name, Source::Delivered(picture))
                })
                .collect()
        }
    };
    names
        .filter_map(|name| Some((name.to_owned(), found.get(name)?.clone())))
        .collect()
}

impl EmojiText {
    fn body(&self, has_emoji: &dyn Fn(&str) -> bool) -> Body {
        let name_of = |id: &ContactId| self.mentioned.get(id).cloned().unwrap_or_default();
        let drawing = Drawing {
            name_of: &name_of,
            has_emoji,
            links: self.links,
        };
        Body::new(&self.body, &self.ranges, &drawing)
    }
}

/// The pictures of a text on show. Dropped, it stops waiting for them.
pub struct EmojiPictures(Rc<Inner>);

struct Inner {
    text: EmojiText,
    here: RefCell<HashMap<String, Media>>,
    files: RefCell<Vec<(String, File)>>,
    loading: RefCell<Option<Task>>,
    changed: Box<dyn Fn()>,
}

impl Files {
    /// `changed` is called for every change after this.
    pub fn emoji(&self, text: &EmojiText, changed: impl Fn() + 'static) -> EmojiPictures {
        let inner = Rc::new(Inner {
            text: text.clone(),
            here: RefCell::default(),
            files: RefCell::default(),
            loading: RefCell::default(),
            changed: Box::new(changed),
        });
        inner.begin(self);
        EmojiPictures(inner)
    }
}

impl EmojiPictures {
    /// The text, with a picture for each name that has one by now.
    pub fn body(&self) -> Body {
        let here = self.0.here.borrow();
        self.0.text.body(&|name| here.contains_key(name))
    }

    pub fn picture(&self, name: &str) -> Option<Media> {
        self.0.here.borrow().get(name).cloned()
    }

    /// The picture as someone else sent it, which the user can take into the collection.
    pub fn delivery(&self, name: &str) -> Option<Attached> {
        let mut sources = self.0.text.sources.iter();
        sources.find_map(|(of, source)| match source {
            Source::Delivered(picture) if of == name => Some(picture.clone()),
            _ => None,
        })
    }

    /// The bytes that are here can't be shown: the name is, instead.
    pub fn is_unreadable(&self, name: &str) {
        if self.0.here.borrow_mut().remove(name).is_none() {
            return;
        }
        let files = self.0.files.borrow();
        let file = files.iter().find(|(of, _)| of == name);
        // It may be fetched once more.
        if let Some((_, file)) = file {
            file.is_unreadable();
        } else {
            (self.0.changed)();
        }
    }
}

impl Inner {
    fn begin(self: &Rc<Self>, files: &Files) {
        let send = &files.app().send;
        let mut missing = Vec::new();
        for (name, source) in &self.text.sources {
            match source {
                Source::Collection(url) => self.is_here(name, url),
                Source::Kept(key) => match send.recent_emoji_image(key) {
                    Some(url) => self.is_here(name, &url),
                    None => missing.push((name.clone(), key.clone())),
                },
                Source::Delivered(picture) => self.show(files, name, picture),
            }
        }
        if missing.is_empty() {
            return;
        }
        let (this, send) = (Rc::downgrade(self), send.clone());
        let work = async move {
            for (name, key) in missing {
                match send.emoji_image(&key).await {
                    Ok(Some(url)) => {
                        let Some(this) = this.upgrade() else { return };
                        this.is_here(&name, &url);
                        (this.changed)();
                    }
                    Ok(None) => {}
                    Err(error) => log::warn!("a kept emoji can't be read: {:?}", error.kind),
                }
            }
        };
        let task = files.app().app().runtime.spawn(work);
        self.loading.replace(Some(task));
    }

    fn is_here(&self, name: &str, url: &str) {
        if let Some(media) = image_of(url) {
            self.here.borrow_mut().insert(name.to_owned(), media);
        }
    }

    fn show(self: &Rc<Self>, files: &Files, name: &str, picture: &Attached) {
        let (this, of) = (Rc::downgrade(self), name.to_owned());
        let file = files.show(picture, &picture.files[0], move || {
            if let Some(this) = this.upgrade()
                && this.look_at(&of)
            {
                (this.changed)();
            }
        });
        self.files.borrow_mut().push((name.to_owned(), file));
        self.look_at(name);
    }

    /// Says whether there is another picture than before, or none any more.
    fn look_at(&self, name: &str) -> bool {
        let files = self.files.borrow();
        let file = files.iter().find(|(of, _)| of == name);
        let media = file.and_then(|(_, file)| file.media());
        let mut here = self.here.borrow_mut();
        let before = match media.clone() {
            Some(media) => here.insert(name.to_owned(), media),
            None => here.remove(name),
        };
        before != media
    }
}

macro_rules! quiet {
    ($($name:ident),*) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )*};
}

quiet!(Written, EmojiText, EmojiPictures);
