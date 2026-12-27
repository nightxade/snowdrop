//! What stands for a person or a group on screen.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::backend::Media;
use snowdrop_pictures::Room;
use snowdrop_view::{Face, Glimpse, Portrait, Portraits, Shape as FaceShape};

use crate::icon::{Icon, Shape};
use crate::near::Near;
use crate::parts::{hue_class, hue_of, set_label};
use crate::picture::{Picture, SPARE};

/// Their picture, or initials on a colour until it is there. Either has the same size.
#[derive(Clone)]
pub struct Avatar {
    pub root: gtk::Overlay,
    inner: Rc<Inner>,
}

struct Inner {
    size: u8,
    portraits: Portraits,
    initials: gtk::Label,
    picture: Picture,
    /// Shows a stranger's picture. Only a large avatar has room for it.
    veil: Option<gtk::Button>,
    portrait: RefCell<Option<Box<Portrait>>>,
    shown: RefCell<Option<Media>>,
    near: RefCell<Option<Near>>,
    asking: RefCell<Option<glib::JoinHandle<()>>>,
    has_been_near: Cell<bool>,
    revealed: RefCell<Option<Subscription>>,
}

impl fmt::Debug for Avatar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Avatar").finish_non_exhaustive()
    }
}

impl Avatar {
    /// `size` in px, one of the `avatar-` classes of the look.
    pub fn new(portraits: &Portraits, size: u8) -> Self {
        Self::with(portraits, size, None)
    }

    /// One that offers to show a picture that is held back.
    pub fn revealing(portraits: &Portraits, size: u8) -> Self {
        let eye = Icon::new(Shape::Eye, (size * 2 / 5).max(12));
        let veil = gtk::Button::builder()
            .css_classes(["avatar-veil"])
            .child(&eye)
            .visible(false)
            .build();
        set_label(&veil, "View photo");
        Self::with(portraits, size, Some(veil))
    }

    fn with(portraits: &Portraits, size: u8, veil: Option<gtk::Button>) -> Self {
        let initials = gtk::Label::builder()
            // The name is beside it.
            .accessible_role(gtk::AccessibleRole::Presentation)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let picture = Picture::new(gtk::ContentFit::Cover);
        let root = gtk::Overlay::builder()
            .accessible_role(gtk::AccessibleRole::Presentation)
            .child(&initials)
            .overflow(gtk::Overflow::Hidden)
            .hexpand(false)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        root.add_overlay(&picture.root);
        if let Some(veil) = &veil {
            root.add_overlay(veil);
        }
        let inner = Rc::new(Inner {
            size,
            portraits: portraits.clone(),
            initials,
            picture,
            veil,
            portrait: RefCell::default(),
            shown: RefCell::default(),
            near: RefCell::default(),
            asking: RefCell::default(),
            has_been_near: Cell::new(false),
            revealed: RefCell::default(),
        });
        let on_reveal = portraits.on_reveal({
            let inner = Rc::downgrade(&inner);
            move || {
                if let Some(inner) = inner.upgrade() {
                    inner.look();
                }
            }
        });
        inner.revealed.replace(Some(on_reveal));
        if let Some(veil) = &inner.veil {
            let inner = Rc::downgrade(&inner);
            veil.connect_clicked(move |_| {
                if let Some(inner) = inner.upgrade() {
                    inner.reveal();
                }
            });
        }
        // It goes on for as long as the widget is there, whoever made it.
        root.connect_map({
            let inner = Rc::clone(&inner);
            move |_| {
                let _ = &inner;
            }
        });
        Self { root, inner }
    }

    /// Whether there is a picture to see, and not only initials.
    pub fn has_picture(&self) -> bool {
        !self.inner.initials.get_visible()
    }

    /// Calls `changed` when that changes.
    pub fn on_picture(&self, changed: impl Fn() + 'static) {
        self.inner
            .initials
            .connect_visible_notify(move |_| changed());
    }

    pub fn draw(&self, face: &Face) {
        let Inner { size, initials, .. } = &*self.inner;
        initials.set_text(&face.initials);
        let mut classes = vec!["avatar".to_owned(), format!("avatar-{size}")];
        if face.shape == FaceShape::Rounded {
            classes.push("rounded".to_owned());
        }
        classes.extend(hue_of(&face.color).map(hue_class));
        let classes: Vec<&str> = classes.iter().map(String::as_str).collect();
        self.root.set_css_classes(&classes);
        if *self.inner.portrait.borrow() == face.portrait {
            return;
        }
        let before = self.inner.portrait.replace(face.portrait.clone());
        let is_same = before
            .zip(face.portrait.as_ref())
            .is_some_and(|(before, now)| before.is_of_same(now));
        if !is_same {
            self.inner.show(None);
        }
        self.inner.look();
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Inner {
    fn stop(&self) {
        self.near.take();
        if let Some(asking) = self.asking.take() {
            asking.abort();
        }
    }

    /// Shows what may be seen now, and gets the rest when it is on screen.
    fn look(self: &Rc<Self>) {
        self.stop();
        let portrait = self.portrait.borrow().clone();
        let Some(portrait) = portrait else {
            self.show(None);
            return;
        };
        match self.portraits.glimpse(&portrait) {
            Glimpse::Settled(picture) => self.show(picture),
            Glimpse::Meanwhile(picture) => {
                // The one from before stays until there is another.
                if picture.is_some() {
                    self.show(picture);
                }
                self.fetch_when_near(portrait);
            }
        }
        if let Some(veil) = &self.veil {
            let is_offered = self
                .portrait
                .borrow()
                .as_ref()
                .is_some_and(|portrait| self.portraits.can_reveal(portrait));
            veil.set_visible(is_offered);
        }
    }

    fn fetch_when_near(self: &Rc<Self>, portrait: Box<Portrait>) {
        if self.has_been_near.get() {
            self.fetch(portrait);
            return;
        }
        let this = Rc::downgrade(self);
        let near = Near::new(&self.picture.root, move || {
            if let Some(this) = this.upgrade() {
                this.has_been_near.set(true);
                this.fetch(portrait);
            }
        });
        self.near.replace(Some(near));
    }

    fn fetch(self: &Rc<Self>, portrait: Box<Portrait>) {
        let (this, portraits) = (Rc::downgrade(self), self.portraits.clone());
        let work = async move {
            let picture = portraits.fetch(&portrait).await;
            if let Some(this) = this.upgrade() {
                this.show(picture);
            }
        };
        self.asking.replace(Some(glib::spawn_future_local(work)));
    }

    fn show(self: &Rc<Self>, picture: Option<Media>) {
        if *self.shown.borrow() == picture {
            return;
        }
        self.shown.replace(picture.clone());
        let Some(picture) = picture else {
            self.picture.clear();
            self.initials.set_visible(true);
            return;
        };
        let side = u32::from(self.size) * SPARE;
        let this = Rc::downgrade(self);
        self.picture
            .show(picture, Room::Over(side, side), move |shown| {
                let Some(this) = this.upgrade() else { return };
                this.initials.set_visible(shown.is_none());
                if shown.is_none() {
                    // Not another picture's.
                    this.picture.root.set_paintable(gtk::gdk::Paintable::NONE);
                }
            });
    }

    fn reveal(&self) {
        let portrait = self.portrait.borrow().clone();
        // The button goes, so the keyboard goes on to what is next.
        if let Some(veil) = &self.veil
            && veil.has_focus()
            && let Some(window) = veil.root()
        {
            window.child_focus(gtk::DirectionType::TabForward);
        }
        if let Some(portrait) = portrait {
            self.portraits.reveal(&portrait);
        }
    }
}
