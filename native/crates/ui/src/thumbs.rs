//! Small pictures of stickers, each in a place that does not change its size.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::backend::Media;
use snowdrop_domain::ConversationId;
use snowdrop_pictures::Room;
use snowdrop_view::compose::StickerCell;
use snowdrop_view::{Sticker, StickerPicture, StickerState};

use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::picture::{Picture, SPARE};
use crate::plan::{Plan, Planned};

/// How far out of view the pictures are fetched already.
const NEAR: f64 = 96.0;

/// Nothing is fetched for it before it is woken.
pub struct Thumb(Rc<Inner>);

struct Inner {
    root: gtk::Box,
    context: Context,
    sticker: Sticker,
    image: Option<Media>,
    side: u32,
    picture: Picture,
    source: RefCell<Option<StickerPicture>>,
    awake: Cell<bool>,
}

impl Thumb {
    /// `side` is the most it can be wide, in px of the design. It is as high as it is wide.
    pub fn new(context: &Context, chat: &ConversationId, cell: StickerCell, side: u32) -> Self {
        let (root, plan) = Planned::parent("sticker-thumb");
        plan.set_plan(Plan::Alone(side, side), context.scale());
        let inner = Rc::new(Inner {
            root,
            context: context.clone(),
            sticker: Sticker {
                chat: chat.clone(),
                content: cell.sticker,
                held: false,
            },
            image: cell.image,
            side,
            picture: Picture::new(gtk::ContentFit::ScaleDown),
            source: RefCell::default(),
            awake: Cell::default(),
        });
        inner.put(&Icon::new(Shape::Sticker, 22));
        Self(inner)
    }

    pub fn root(&self) -> &gtk::Box {
        &self.0.root
    }

    pub fn wake(&self) {
        self.0.wake();
    }
}

/// Wakes the ones in `grid` as they come near what `place` shows of it.
pub fn wake_near(place: &gtk::ScrolledWindow, grid: &gtk::Grid, thumbs: &Rc<[Thumb]>, scale: f64) {
    let wake = || {
        let (thumbs, near) = (Rc::downgrade(thumbs), NEAR * scale);
        let grid = grid.downgrade();
        move |at: &gtk::Adjustment| {
            let (thumbs, grid, at) = (thumbs.clone(), grid.clone(), at.clone());
            // Once everything has its place.
            glib::idle_add_local_once(move || {
                if let (Some(thumbs), Some(grid)) = (thumbs.upgrade(), grid.upgrade()) {
                    let seen = at.value() - near..at.value() + at.page_size() + near;
                    wake_those_in(&thumbs, &grid, &seen);
                }
            });
        }
    };
    let at = place.vadjustment();
    at.connect_value_changed(wake());
    at.connect_changed(wake());
}

fn wake_those_in(thumbs: &[Thumb], grid: &gtk::Grid, seen: &Range<f64>) {
    for thumb in thumbs.iter().filter(|thumb| !thumb.0.awake.get()) {
        let place = thumb.0.root.compute_bounds(grid);
        let is_near = place.is_some_and(|place| {
            let (top, high) = (f64::from(place.y()), f64::from(place.height()));
            high > 0.0 && top < seen.end && top + high > seen.start
        });
        if is_near {
            thumb.wake();
        }
    }
}

impl Inner {
    fn put(&self, part: &impl IsA<gtk::Widget>) {
        while let Some(before) = self.root.first_child() {
            self.root.remove(&before);
        }
        self.root.append(part);
    }

    fn wake(self: &Rc<Self>) {
        self.awake.set(true);
        if let Some(image) = &self.image {
            self.show(image.clone());
            return;
        }
        let this = Rc::downgrade(self);
        let source = self.context.files.sticker(&self.sticker, move || {
            if let Some(this) = this.upgrade() {
                let state = this.source.borrow().as_ref().map(StickerPicture::state);
                match state {
                    Some(StickerState::Ready(media)) => this.show(media),
                    Some(StickerState::Missing) => this.fall_back(),
                    _ => {}
                }
            }
        });
        self.source.replace(Some(source));
    }

    fn show(self: &Rc<Self>, media: Media) {
        let this = Rc::downgrade(self);
        let screen = u32::try_from(self.root.scale_factor()).unwrap_or(1) * SPARE;
        let room = Room::Within(self.side * screen, self.side * screen);
        self.picture.show(media, room, move |size| {
            if let Some(this) = this.upgrade() {
                match size {
                    Some(_) => this.put(&this.picture.root),
                    None => this.fall_back(),
                }
            }
        });
    }

    fn fall_back(&self) {
        if let Some(emoji) = self.sticker.emoji() {
            let emoji = gtk::Label::builder()
                .css_classes(["sticker-emoji"])
                .label(emoji)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            self.put(&emoji);
        }
    }
}
