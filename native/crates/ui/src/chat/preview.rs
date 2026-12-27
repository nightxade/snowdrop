//! The card of a link in a message. It opens what the text already shows, and nothing else.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_pictures::Room;
use snowdrop_view::{Attached, File, FileState, MessageRow, Preview, PreviewPicture};

use super::Here;
use super::files::Settled;
use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::parts::name;
use crate::picture::{Picture, SPARE};
use crate::plan::{Plan, Planned};
use crate::style::Mark;

/// How wide it is, if there is room, in px of the design.
const WIDTH: u32 = 400;

pub struct PreviewCard {
    pub root: gtk::Box,
    plan: Planned,
    here: Here,
    settled: Settled,
    shown: RefCell<Option<(Preview, Option<Banner>)>>,
}

impl PreviewCard {
    pub fn new(here: &Here, settled: Settled) -> Self {
        let (root, plan) = Planned::parent("link-place");
        root.set_visible(false);
        Self {
            root,
            plan,
            here: here.clone(),
            settled,
            shown: RefCell::default(),
        }
    }

    pub fn draw(&self, of: &MessageRow) {
        let context = &self.here.context;
        self.root.set_visible(of.preview.is_some());
        self.plan.set_plan(Plan::Card(WIDTH), context.scale());
        if self.shown.borrow().as_ref().map(|(shown, _)| shown) == of.preview.as_ref() {
            return;
        }
        self.settled.around(&self.root, || {
            while let Some(before) = self.root.first_child() {
                self.root.remove(&before);
            }
            let shown = of.preview.as_ref().map(|preview| {
                let (card, banner) = card(context, preview);
                self.root.append(&card);
                (preview.clone(), banner)
            });
            self.shown.replace(shown);
        });
    }
}

fn card(context: &Context, preview: &Preview) -> (gtk::Widget, Option<Banner>) {
    let banner = preview
        .picture
        .as_ref()
        .map(|picture| of_card(context, picture));
    let is_wide = preview.picture.as_ref().is_some_and(|p| p.wide);
    let way = if is_wide {
        gtk::Orientation::Vertical
    } else {
        gtk::Orientation::Horizontal
    };
    let inside = gtk::Box::builder()
        .orientation(way)
        .css_classes(["link-inside"])
        .build();
    let accent = gtk::Box::builder().css_classes(["link-accent"]).build();
    inside.append(&accent);
    inside.append(&words(preview));
    if let Some(banner) = &banner {
        inside.append(&banner.0.root);
    }
    let card: gtk::Widget = if preview.held {
        inside.set_overflow(gtk::Overflow::Hidden);
        inside.clone().upcast()
    } else {
        let link = gtk::Button::builder()
            .child(&inside)
            .accessible_role(gtk::AccessibleRole::Link)
            .overflow(gtk::Overflow::Hidden)
            .focusable(false)
            .build();
        link.set_cursor_from_name(Some("pointer"));
        let label = preview.title.as_ref().unwrap_or(&preview.host);
        name(&link, &format!("{label}, {}", preview.host));
        let (open, url) = (Rc::clone(&context.open_link), preview.url.clone());
        link.connect_clicked(move |_| open(&url));
        link.upcast()
    };
    card.add_css_class("link-card");
    card.mark("wide", is_wide);
    (card, banner)
}

fn words(preview: &Preview) -> gtk::Box {
    let words = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["link-words"])
        .hexpand(true)
        .build();
    let host = crate::parts::line("link-host");
    host.set_text(&preview.host);
    let line = crate::parts::row(&[Icon::new(Shape::Link, 12).upcast_ref(), host.upcast_ref()]);
    words.append(&line);
    if let Some(text) = &preview.title {
        let title = crate::parts::line("link-title");
        title.set_text(text);
        words.append(&title);
    }
    if let Some(text) = &preview.description {
        let description = gtk::Label::builder()
            .css_classes(["link-about"])
            .label(text)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(3)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        words.append(&description);
    }
    words
}

fn of_card(context: &Context, of: &PreviewPicture) -> Banner {
    let (wide, high) = of.size;
    // Across all of the card, or as it is and beside the words.
    let size = if of.wide {
        (WIDTH, (WIDTH * high / wide).max(1))
    } else {
        of.size
    };
    let banner = Banner::new(context, "link-picture", &of.file, size);
    if !of.wide {
        banner.root().set_valign(gtk::Align::Center);
    }
    banner
}

/// The picture of a link. Its place stays blank where there is none to be had.
pub struct Banner(Rc<Inner>);

struct Inner {
    root: gtk::Box,
    picture: Picture,
    size: (u32, u32),
    /// What the picture was made from, so that it is not made again.
    shows: Cell<Option<*const u8>>,
    file: RefCell<Option<File>>,
}

impl Banner {
    pub fn new(context: &Context, class: &str, of: &Attached, size: (u32, u32)) -> Self {
        let (root, plan) = Planned::parent(class);
        root.set_overflow(gtk::Overflow::Hidden);
        plan.set_plan(Plan::Alone(size.0, size.1), context.scale());
        let picture = Picture::new(gtk::ContentFit::Cover);
        root.append(&picture.root);
        let inner = Rc::new(Inner {
            root,
            picture,
            size,
            shows: Cell::default(),
            file: RefCell::default(),
        });
        let changed = Rc::downgrade(&inner);
        let file = context.files.show(of, &of.files[0], move || {
            if let Some(this) = changed.upgrade() {
                this.draw();
            }
        });
        inner.file.replace(Some(file));
        inner.draw();
        Self(inner)
    }

    pub fn root(&self) -> &gtk::Box {
        &self.0.root
    }
}

impl Inner {
    fn draw(self: &Rc<Self>) {
        let media = self.file.borrow().as_ref().map(File::state);
        let Some(FileState::Ready(media)) = media else {
            self.shows.take();
            self.picture.clear();
            return;
        };
        let shows = Some(media.bytes.as_ptr());
        if self.shows.replace(shows) == shows {
            return;
        }
        let screen = u32::try_from(self.root.scale_factor()).unwrap_or(1) * SPARE;
        let room = Room::Over(self.size.0 * screen, self.size.1 * screen);
        let this = Rc::downgrade(self);
        self.picture.show(media, room, move |size| {
            if let (None, Some(this)) = (size, this.upgrade())
                && let Some(file) = &*this.file.borrow()
            {
                file.is_unreadable();
            }
        });
    }
}
