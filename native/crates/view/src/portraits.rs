//! The pictures of people and groups.
//!
//! A stranger's is not fetched or shown until the user lets it: by accepting the chat, or for that
//! one person by asking to see it. What was asked for is forgotten when the app closes.

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, Media};
use snowdrop_core::stores::custom_emoji::image_of;
use snowdrop_core::{Emitter, Subscription};
use snowdrop_domain::ContactId;
use snowdrop_domain::avatar::AvatarRef;

use crate::face::Portrait;

/// Cheap to clone.
#[derive(Clone)]
pub struct Portraits(Rc<Inner>);

struct Inner {
    app: Rc<Snowdrop>,
    asked_for: RefCell<HashSet<ContactId>>,
    revealed: Emitter<()>,
}

/// What there is to show of someone at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Glimpse {
    /// All there is.
    Settled(Option<Media>),
    /// Until [`Portraits::fetch`] has answered.
    Meanwhile(Option<Media>),
}

impl fmt::Debug for Portraits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Portraits").finish_non_exhaustive()
    }
}

impl Portraits {
    pub fn new(app: &Rc<Snowdrop>) -> Self {
        Self(Rc::new(Inner {
            app: Rc::clone(app),
            asked_for: RefCell::default(),
            revealed: Emitter::default(),
        }))
    }

    fn is_held(&self, portrait: &Portrait) -> bool {
        portrait.held
            && match &portrait.who {
                AvatarRef::Contact(who) => !self.0.asked_for.borrow().contains(who),
                AvatarRef::Group(_) => true,
            }
    }

    pub fn glimpse(&self, portrait: &Portrait) -> Glimpse {
        if self.is_held(portrait) {
            return Glimpse::Settled(None);
        }
        let known = || portrait.known.as_deref().and_then(image_of);
        let app = self.0.app.app();
        if !app.can(Feature::Avatars) {
            return Glimpse::Settled(known());
        }
        match app.backend.known_avatar(&portrait.who) {
            Some(answer) => Glimpse::Settled(answer.or_else(known)),
            None => Glimpse::Meanwhile(known()),
        }
    }

    /// For what is on screen only. Asked for once: a failure is not tried again by itself.
    pub async fn fetch(&self, portrait: &Portrait) -> Option<Media> {
        if self.is_held(portrait) {
            return None;
        }
        let backend = &self.0.app.app().backend;
        let answer = backend.avatar(&portrait.who).await;
        let answer = answer.unwrap_or_else(|error| {
            log::debug!("a picture can't be fetched: {:?}", error.kind);
            None
        });
        answer.or_else(|| portrait.known.as_deref().and_then(image_of))
    }

    /// Whether a picture is held back that the user can ask to see.
    pub fn can_reveal(&self, portrait: &Portrait) -> bool {
        portrait.exists && self.is_held(portrait)
    }

    pub fn reveal(&self, portrait: &Portrait) {
        if let AvatarRef::Contact(who) = &portrait.who
            && self.0.asked_for.borrow_mut().insert(who.clone())
        {
            self.0.revealed.emit(&());
        }
    }

    /// Calls `then` after each [`Portraits::reveal`].
    pub fn on_reveal(&self, then: impl Fn() + 'static) -> Subscription {
        self.0.revealed.subscribe(move |()| then())
    }
}
