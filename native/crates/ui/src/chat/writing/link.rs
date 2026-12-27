//! The preview that goes along with what is written.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_pictures::Room;
use snowdrop_view::compose::{FoundLink, Link, LinkCard, LinkPicture};

use crate::chat::preview::Banner;
use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::parts::{icon_button, line};
use crate::picture::{Picture, SPARE};
use crate::plan::{Plan, Planned};
use crate::style::Mark;

/// Its picture, in px of the design.
const SIDE: u32 = 32;

pub struct LinkBar {
    pub root: gtk::Box,
    _inner: Rc<Inner>,
    _watching: Subscription,
}

struct Inner {
    context: Context,
    root: gtk::Box,
    /// What the button to take it off stands beside.
    place: gtk::Box,
    drawn: RefCell<Option<Drawn>>,
}

/// The picture, which is drawn only as long as this is kept.
#[allow(dead_code, reason = "kept for what it does")]
enum Drawn {
    Sent(Banner),
    Fetched(Picture),
}

impl LinkBar {
    /// `taken_off` runs after the user did that, which takes the button they pressed away.
    pub fn new(context: &Context, link: &Rc<Link>, taken_off: impl Fn() + 'static) -> Self {
        let place = gtk::Box::builder()
            .css_classes(["link-bar-place"])
            .hexpand(true)
            .build();
        let remove = icon_button(Shape::X, "Remove link preview", "small");
        remove.add_css_class("remove");
        let root = gtk::Box::builder().css_classes(["link-bar"]).build();
        root.hook("composer-link-preview");
        root.append(&place);
        root.append(&remove);
        let of = Rc::downgrade(link);
        remove.connect_clicked(move |_| {
            // First, or GTK gives the focus to whatever is next.
            taken_off();
            if let Some(link) = of.upgrade() {
                link.dismiss();
            }
        });
        let inner = Rc::new(Inner {
            context: context.clone(),
            root: root.clone(),
            place,
            drawn: RefCell::default(),
        });
        let this = Rc::clone(&inner);
        let watching = link.card.watch(Option::clone, move |card| {
            this.draw(card.as_ref());
        });
        Self {
            root,
            _inner: inner,
            _watching: watching,
        }
    }
}

impl Inner {
    fn draw(&self, card: Option<&LinkCard>) {
        self.root.set_visible(card.is_some());
        self.drawn.take();
        while let Some(before) = self.place.first_child() {
            self.place.remove(&before);
        }
        match card {
            Some(LinkCard::Fetching) => {
                let icon = Icon::new(Shape::Link, 14);
                let says = line("link-bar-fetching");
                says.set_text("Fetching a preview…");
                self.place.append(&icon);
                self.place.append(&says);
            }
            Some(LinkCard::Found(found)) => self.show(found),
            None => {}
        }
    }

    fn show(&self, found: &FoundLink) {
        if let Some(picture) = &found.picture {
            self.place.append(&self.picture(picture));
        } else {
            let icon = Icon::new(Shape::Link, 16);
            icon.add_css_class("link-bar-icon");
            self.place.append(&icon);
        }
        let host = line("link-bar-host");
        host.set_text(&found.host);
        let title = line("link-bar-title");
        title.set_text(&found.title);
        let words = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        words.append(&host);
        words.append(&title);
        self.place.append(&words);
    }

    fn picture(&self, picture: &LinkPicture) -> gtk::Box {
        let media = match picture {
            LinkPicture::Sent(file) => {
                let banner = Banner::new(&self.context, "link-bar-picture", file, (SIDE, SIDE));
                let root = banner.root().clone();
                self.drawn.replace(Some(Drawn::Sent(banner)));
                return root;
            }
            LinkPicture::Fetched(media) => media.clone(),
        };
        let (root, plan) = Planned::parent("link-bar-picture");
        root.set_overflow(gtk::Overflow::Hidden);
        plan.set_plan(Plan::Alone(SIDE, SIDE), self.context.scale());
        let picture = Picture::new(gtk::ContentFit::Cover);
        root.append(&picture.root);
        let screen = u32::try_from(self.root.scale_factor()).unwrap_or(1) * SPARE;
        let place = Room::Over(SIDE * screen, SIDE * screen);
        picture.show(media, place, |_| {});
        self.drawn.replace(Some(Drawn::Fetched(picture)));
        root
    }
}
