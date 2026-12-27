//! The preview of the link in a text that is being written: one, of the first link there is.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{FileData, Media, OutgoingPreview};
use snowdrop_core::services::send::EditPreview;
use snowdrop_core::{Store, Subscription, Task};
use snowdrop_domain::Message;
use snowdrop_domain::links::explicit;

use super::writing::Writing;
use crate::files::Attached;
use crate::look::Look;
use crate::preview::{Preview, shown_host};

/// How long the text rests before its link is looked up: half an address is none.
const REST: Duration = Duration::from_millis(600);

#[derive(Clone, PartialEq, Eq)]
pub enum LinkCard {
    Fetching,
    Found(FoundLink),
}

#[derive(Clone, PartialEq, Eq)]
pub struct FoundLink {
    /// "example.com"
    pub host: String,
    pub title: String,
    pub picture: Option<LinkPicture>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum LinkPicture {
    /// The one that was sent with the message, to be fetched like any file of it.
    Sent(Attached),
    Fetched(Media),
}

/// Quiet about what it leads to.
impl fmt::Debug for LinkCard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Fetching => "Fetching",
            Self::Found(_) => "Found",
        })
    }
}

impl fmt::Debug for FoundLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FoundLink").finish_non_exhaustive()
    }
}

impl fmt::Debug for LinkPicture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkPicture").finish_non_exhaustive()
    }
}

/// Which link the user wants no preview for.
enum Dismissed {
    /// Forgotten once there is no link: the same one pasted later is a new one.
    Here(RefCell<Option<String>>),
    /// With the edit, which outlives its row.
    WithTheEdit,
}

/// The preview the edited message was sent with.
struct Sent {
    url: String,
    card: FoundLink,
}

enum Lookup {
    Running { _task: Task },
    Done(Option<OutgoingPreview>),
}

pub struct Link {
    /// Nothing while there is no link, or nothing to show for it.
    pub card: Store<Option<LinkCard>>,
    inner: Rc<Inner>,
    _watching: Vec<Subscription>,
}

struct Inner {
    app: Rc<Snowdrop>,
    writing: Rc<Writing>,
    card: Store<Option<LinkCard>>,
    dismissed: Dismissed,
    sent: Option<Sent>,
    /// The message can have one.
    allowed: bool,
    lookup: RefCell<Option<(String, Lookup)>>,
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Link").finish_non_exhaustive()
    }
}

impl Link {
    /// Of a new message.
    pub(super) fn new(app: &Rc<Snowdrop>, writing: &Rc<Writing>) -> Self {
        Self::with(
            app,
            writing,
            Dismissed::Here(RefCell::default()),
            None,
            true,
        )
    }

    /// Of a message that is edited. The one it was sent with stays as long as its link does.
    pub(super) fn of_edit(app: &Rc<Snowdrop>, writing: &Rc<Writing>, message: &Message) -> Self {
        // An edit can't send both files and a preview.
        let allowed = message.attachments.is_empty();
        let sent = message.previews.as_ref().and_then(|all| all.first());
        let sent = sent.filter(|_| allowed).map(|sent| {
            let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
            let picture = Preview::of(&look, message).and_then(|card| card.picture);
            Sent {
                url: sent.url.clone(),
                card: FoundLink {
                    host: shown_host(&sent.url),
                    title: sent.title.clone().unwrap_or_else(|| sent.url.clone()),
                    picture: picture.map(|picture| LinkPicture::Sent(picture.file)),
                },
            }
        });
        Self::with(app, writing, Dismissed::WithTheEdit, sent, allowed)
    }

    fn with(
        app: &Rc<Snowdrop>,
        writing: &Rc<Writing>,
        dismissed: Dismissed,
        sent: Option<Sent>,
        allowed: bool,
    ) -> Self {
        let card = Store::new(None);
        let inner = Rc::new(Inner {
            app: Rc::clone(app),
            writing: Rc::clone(writing),
            card: card.clone(),
            dismissed,
            sent,
            allowed,
            lookup: RefCell::default(),
        });
        inner.follow();
        let follows = || {
            let this = Rc::downgrade(&inner);
            move || {
                if let Some(this) = this.upgrade() {
                    this.follow();
                }
            }
        };
        let (changed, replaced) = (follows(), follows());
        let watching = vec![
            writing.changed.subscribe(move |()| changed()),
            writing.replaced.subscribe(move |()| replaced()),
            app.stores.settings.subscribe(follows()),
            app.stores.session.subscribe(follows()),
        ];
        Self {
            card,
            inner,
            _watching: watching,
        }
    }

    /// The user wants none for this link.
    pub fn dismiss(&self) {
        let Some(url) = first_link(&self.inner.writing.text()) else {
            return;
        };
        match &self.inner.dismissed {
            Dismissed::Here(dismissed) => drop(dismissed.replace(Some(url))),
            Dismissed::WithTheEdit => {
                let ui = &self.inner.app.stores.ui;
                ui.update(|ui| ui.dismiss_edit_preview(url));
            }
        }
        self.inner.follow();
    }

    /// What was found, to be sent along.
    pub(super) fn found(&self) -> Option<OutgoingPreview> {
        match &*self.inner.lookup.borrow() {
            Some((_, Lookup::Done(found))) => found.clone(),
            _ => None,
        }
    }

    /// What the edit does about it: the card on show decides.
    pub(super) fn for_edit(&self) -> EditPreview {
        match (self.found(), &*self.card.get()) {
            (Some(found), _) => EditPreview::New(found),
            // Its own, as nothing else was found.
            (None, Some(LinkCard::Found(_))) => EditPreview::Keep,
            (None, _) => EditPreview::Drop,
        }
    }
}

fn first_link(text: &str) -> Option<String> {
    let first = explicit(text).into_iter().next();
    first.map(|link| link.href)
}

impl Inner {
    fn is_dismissed(&self, url: &str) -> bool {
        match &self.dismissed {
            Dismissed::Here(dismissed) => dismissed.borrow().as_deref() == Some(url),
            Dismissed::WithTheEdit => {
                let ui = self.app.stores.ui.get();
                let editing = ui.editing();
                editing.is_some_and(|edit| edit.dismissed_preview.as_deref() == Some(url))
            }
        }
    }

    /// The text may have another link now, or none.
    fn follow(self: &Rc<Self>) {
        let url = first_link(&self.writing.text());
        if let (None, Dismissed::Here(dismissed)) = (&url, &self.dismissed) {
            dismissed.take();
        }
        let url = url.filter(|url| !self.is_dismissed(url));
        let sent = self.sent.as_ref();
        let sent = sent.filter(|sent| url.as_ref() == Some(&sent.url));
        let fetches = self.allowed && self.app.app().privacy().link_previews;
        let wanted = url.filter(|_| sent.is_none() && fetches);
        self.look_up(wanted);
        let card = match (sent, &*self.lookup.borrow()) {
            (Some(sent), _) => Some(LinkCard::Found(sent.card.clone())),
            (None, Some((_, Lookup::Running { .. }))) => Some(LinkCard::Fetching),
            (None, Some((_, Lookup::Done(found)))) => found.as_ref().map(card_of),
            (None, None) => None,
        };
        let changed = *self.card.get() != card;
        if changed {
            self.card.update(|shown| *shown = card);
        }
    }

    /// Looks a link up once. Another one takes its place, and ends a lookup that still runs.
    fn look_up(self: &Rc<Self>, wanted: Option<String>) {
        let is_same = self.lookup.borrow().as_ref().map(|(url, _)| url) == wanted.as_ref();
        if is_same {
            return;
        }
        let previews = self.app.link_previews.clone();
        let lookup = wanted.zip(previews).map(|(url, previews)| {
            let runtime = self.app.app().runtime.clone();
            let (this, asked) = (Rc::downgrade(self), url.clone());
            let rest = {
                let runtime = runtime.clone();
                async move { runtime.sleep(REST).await }
            };
            let work = async move {
                rest.await;
                let found = previews.fetch(&asked).await;
                if let Some(this) = this.upgrade() {
                    this.lookup.replace(Some((asked, Lookup::Done(found))));
                    this.follow();
                }
            };
            (
                url,
                Lookup::Running {
                    _task: runtime.spawn(work),
                },
            )
        });
        self.lookup.replace(lookup);
    }
}

fn card_of(found: &OutgoingPreview) -> LinkCard {
    let picture = found.image.as_ref().and_then(|image| match &image.data {
        FileData::Memory(bytes) => Some(LinkPicture::Fetched(Media {
            content_type: image.content_type.clone(),
            bytes: bytes.clone(),
        })),
        FileData::Disk(_) => None,
    });
    LinkCard::Found(FoundLink {
        host: shown_host(&found.url),
        title: found.title.clone(),
        picture,
    })
}
