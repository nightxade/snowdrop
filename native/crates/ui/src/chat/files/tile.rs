//! A picture or a video in a message, or what stands in its place.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::backend::Media;
use snowdrop_domain::attachments::{AttachmentKind, attachment_kind};
use snowdrop_domain::message::Attachment;
use snowdrop_pictures::Room;
use snowdrop_player::first_picture;
use snowdrop_view::{Attached, File, FileState, Offer, fitted};

use super::{Settled, offer_icon};
use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::keyed::Drawn;
use crate::parts::name;
use crate::picture::Picture;
use crate::style::Mark;

/// Pictures are decoded for this many times the size they are drawn at, so that they stay sharp
/// at any zoom without being decoded again.
const SPARE: u32 = 2;

/// One place in the grid.
#[derive(Clone)]
pub struct Place {
    pub all: Rc<Attached>,
    pub file: Attachment,
    /// It is the only one.
    pub alone: bool,
    /// How many more the message has than there are places, on the last one.
    pub more: usize,
}

pub struct Tile(Rc<Inner>);

struct Inner {
    root: gtk::Box,
    status: gtk::Box,
    icon: Icon,
    says: gtk::Label,
    offer: gtk::Button,
    open: gtk::Button,
    picture: Picture,
    /// Until there is a picture of the video.
    still: RefCell<Option<glib::JoinHandle<()>>>,
    more: gtk::Label,
    is_video: bool,
    place: RefCell<Place>,
    /// What the picture was made from, so that it is not made again.
    shows: Cell<Option<*const u8>>,
    file: RefCell<Option<File>>,
    settled: Settled,
}

/// Shows the file known by this name over the whole window.
pub type Opens = Rc<dyn Fn(&str)>;

impl Tile {
    pub fn new(context: &Context, place: &Place, settled: Settled, opens: Opens) -> Self {
        let is_video = attachment_kind(&place.file) == AttachmentKind::Video;
        let root = gtk::Box::builder()
            .css_classes(["media-tile"])
            .overflow(gtk::Overflow::Hidden)
            .build();

        let icon = Icon::new(Shape::ImageOff, 20);
        let says = gtk::Label::builder()
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let offer = gtk::Button::builder()
            .css_classes(["media-offer"])
            .halign(gtk::Align::Center)
            .focusable(false)
            .build();
        let status = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["media-status"])
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        status.append(&icon);
        status.append(&says);
        status.append(&offer);

        let fit = if place.alone {
            gtk::ContentFit::Contain
        } else {
            gtk::ContentFit::Cover
        };
        let picture = Picture::new(fit);
        let more = gtk::Label::builder().css_classes(["media-more"]).build();
        let layers = gtk::Overlay::builder().child(&picture.root).build();
        if is_video {
            let play = gtk::Box::builder()
                .css_classes(["media-play"])
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Center)
                .build();
            let shape = Icon::new(Shape::Play, 20).filled();
            shape.set_hexpand(true);
            play.append(&shape);
            layers.add_overlay(&play);
        }
        layers.add_overlay(&more);
        let open = gtk::Button::builder()
            .css_classes(["media-open"])
            .child(&layers)
            .hexpand(true)
            .vexpand(true)
            .focusable(false)
            .build();
        open.set_cursor_from_name(Some("zoom-in"));
        root.append(&status);
        root.append(&open);

        let this = Rc::new(Inner {
            root,
            status,
            icon,
            says,
            offer,
            open,
            picture,
            still: RefCell::default(),
            more,
            is_video,
            place: RefCell::new(place.clone()),
            shows: Cell::default(),
            file: RefCell::default(),
            settled,
        });
        let changed = Rc::downgrade(&this);
        let file = context.files.show(&place.all, &place.file, move || {
            if let Some(this) = changed.upgrade() {
                this.settled.around(&this.root, || this.draw());
            }
        });
        this.file.replace(Some(file));
        let pressed = Rc::downgrade(&this);
        this.offer.connect_clicked(move |_| {
            if let Some(this) = pressed.upgrade()
                && let Some(file) = &*this.file.borrow()
            {
                file.accept();
            }
        });
        let pressed = Rc::downgrade(&this);
        this.open.connect_clicked(move |_| {
            if let Some(this) = pressed.upgrade() {
                let id = this.place.borrow().file.id.clone();
                opens(&id);
            }
        });
        Self(this)
    }

    pub fn is_sent_as(&self, file: &Attachment) {
        if let Some(shown) = &*self.0.file.borrow() {
            shown.is_sent_as(file);
        }
    }
}

impl Inner {
    fn draw(self: &Rc<Self>) {
        let file = self.file.borrow();
        let Some(file) = &*file else { return };
        let place = self.place.borrow();
        let pending = place.all.pending;
        let state = file.state();
        let ready = matches!(state, FileState::Ready(_));
        self.status.set_visible(!ready);
        self.open.set_visible(ready);
        self.more.set_visible(place.more > 0);
        self.more.set_text(&format!("+{}", place.more));
        let title = file.title();
        if let FileState::Ready(media) = state {
            self.root.mark_as("state", "ready");
            let and_more = match place.more {
                0 => String::new(),
                more => format!(", and {more} more"),
            };
            name(&self.open, &format!("Open {title}{and_more}"));
            let shows = Some(media.bytes.as_ptr());
            if self.shows.replace(shows) != shows {
                if self.is_video {
                    self.look_into(media);
                } else {
                    let this = Rc::downgrade(self);
                    self.picture.show(media, self.room(&place), move |size| {
                        if let (None, Some(this)) = (size, this.upgrade()) {
                            this.is_unreadable();
                        }
                    });
                }
            }
            return;
        }
        self.shows.take();
        self.stop_looking();
        self.root.mark("blank", false);
        self.picture.clear();
        let offer = file.offer();
        let says = file.tile(pending);
        let look = match state {
            FileState::Held => "held",
            _ if says.failed => "error",
            _ => "loading",
        };
        self.root.mark_as("state", look);
        name(&self.root, &title);
        self.status.set_visible(!says.says.is_empty());
        self.status.set_tooltip_text(says.detail);
        self.icon.mark("spinning", state == FileState::FromPhone);
        self.icon.set_shape(match state {
            FileState::FromPhone => Shape::Loader,
            FileState::Held if self.is_video => Shape::Video,
            _ => Shape::ImageOff,
        });
        self.says.set_text(&says.says);
        self.offer.set_visible(offer.is_some());
        if let Some(offer) = offer {
            let line = gtk::Box::builder().css_classes(["line"]).build();
            line.append(&Icon::new(offer_icon(offer), 12));
            line.append(&gtk::Label::new(Some(offer.label())));
            self.offer.set_child(Some(&line));
            name(
                &self.offer,
                &match offer {
                    Offer::Download => format!("Download {title}"),
                    other => other.label().to_owned(),
                },
            );
        }
    }

    /// Shows the first picture of a video.
    fn look_into(self: &Rc<Self>, media: Media) {
        self.root.mark("blank", true);
        let this = Rc::downgrade(self);
        let work = async move {
            let found = match first_picture(media.bytes).await {
                Ok(found) => found,
                Err(error) => {
                    log::error!("{error}");
                    None
                }
            };
            let Some(this) = this.upgrade() else { return };
            this.root.mark("blank", false);
            match found {
                Some(picture) => this.picture.root.set_paintable(Some(&picture)),
                None => this.is_unreadable(),
            }
        };
        self.stop_looking();
        self.still.replace(Some(glib::spawn_future_local(work)));
    }

    fn stop_looking(&self) {
        if let Some(work) = self.still.take() {
            work.abort();
        }
    }

    fn is_unreadable(&self) {
        self.shows.take();
        if let Some(file) = &*self.file.borrow() {
            file.is_unreadable();
        }
    }

    fn room(&self, place: &Place) -> Room {
        let screen = u32::try_from(self.root.scale_factor()).unwrap_or(1) * SPARE;
        if place.alone {
            let (width, height) = fitted(&place.file);
            Room::Within(width * screen, height * screen)
        } else {
            // The largest place there is, the first of three.
            Room::Over(267 * screen, 300 * screen)
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.stop_looking();
    }
}

impl Drawn<Place> for Tile {
    fn root(&self) -> gtk::Widget {
        self.0.root.clone().upcast()
    }

    fn draw(&self, now: &Place) {
        self.0.place.replace(now.clone());
        if let Some(file) = &*self.0.file.borrow() {
            file.set_held(now.all.held);
        }
        self.0.draw();
    }
}
