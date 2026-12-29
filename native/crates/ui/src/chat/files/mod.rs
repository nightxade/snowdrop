//! The files of a message: pictures and videos in a grid, a card for each of the others.

mod bars;
mod card;
mod tile;
pub mod voice;

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_domain::MessageId;
use snowdrop_view::{Attached, Frame, MessageRow, Offer, OnceGone, fitted};

use super::Here;
use crate::context::Context;
use crate::icon::Shape;
use crate::keyed::Keyed;
use crate::plan::{Plan, Planned};
use crate::viewer::Run;
use card::{Card, Entry};
use tile::{Opens, Place, Tile};

pub struct FileList {
    pub root: gtk::Box,
    context: Context,
    plan: Planned,
    grid: gtk::Box,
    tiles: RefCell<Keyed<String, Tile>>,
    cards: RefCell<Keyed<String, Card>>,
    settled: Settled,
    shown: Rc<RefCell<Option<Shown>>>,
    opens: Opens,
}

struct Shown {
    all: Rc<Attached>,
    /// Whose they are.
    by: String,
    message: MessageId,
}

/// Hears when the buttons of a file are others than before, and whether the one with the focus is
/// among those that went.
#[derive(Clone)]
pub struct Settled(pub Rc<dyn Fn(bool)>);

impl Settled {
    pub fn around(&self, root: &gtk::Box, change: impl FnOnce()) {
        let had = has_focus(root);
        change();
        (self.0)(had && !has_focus(root));
    }
}

/// Whether something in there has the focus.
pub fn has_focus(root: &gtk::Box) -> bool {
    let window = root.root().and_downcast::<gtk::Window>();
    let focus = window.and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
    // One that is hidden may still have it for now.
    focus.is_some_and(|focus| focus.is_ancestor(root) && focus.is_mapped())
}

pub const fn offer_icon(offer: Offer) -> Shape {
    match offer {
        Offer::Download => Shape::Download,
        Offer::Retry => Shape::RotateCw,
        Offer::FromPhone => Shape::Smartphone,
    }
}

impl FileList {
    pub fn new(here: &Here, settled: Settled) -> Self {
        let column = |class: &str| {
            gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes([class])
                .build()
        };
        let root = column("files");
        let (grid, plan) = Planned::parent("media-grid");
        grid.set_overflow(gtk::Overflow::Hidden);
        let cards = column("file-cards");
        root.append(&grid);
        root.append(&cards);
        root.set_visible(false);
        let shown = Rc::<RefCell<Option<Shown>>>::default();
        let (what, viewer) = (Rc::downgrade(&shown), here.context.viewer.clone());
        let (from, rows) = (root.downgrade(), Rc::clone(&here.rows));
        let opens = Rc::new(move |id: &str| {
            let (Some(what), Some(from)) = (what.upgrade(), from.upgrade()) else {
                return;
            };
            let what = what.borrow();
            if let Some(Shown { all, by, message }) = &*what {
                // That is where it comes back to.
                if !has_focus(&from) {
                    rows.focus(message);
                }
                let run = Run {
                    frames: Frame::of_message(all, by),
                    key: id.to_owned(),
                    once_gone: OnceGone::Next,
                    went: Box::new(|_| {}),
                };
                viewer.open(&from, run);
            }
        });
        Self {
            root,
            context: here.context.clone(),
            plan,
            tiles: RefCell::new(Keyed::new(grid.clone())),
            grid,
            cards: RefCell::new(Keyed::new(cards)),
            settled,
            shown,
            opens,
        }
    }

    pub fn draw(&self, of: &MessageRow) {
        let now = of.files.clone().map(Rc::new);
        let shown = now.clone().map(|all| Shown {
            all,
            by: of.name.clone(),
            message: of.id.clone(),
        });
        let before = self.shown.replace(shown).map(|before| before.all);
        self.context.viewer.follow(&self.root, || {
            let all = now.as_ref();
            all.map_or_else(Vec::new, |all| Frame::of_message(all, &of.name))
        });
        self.root.set_visible(now.is_some());
        let Some(now) = now else {
            self.tiles.borrow_mut().show(std::iter::empty(), |place| {
                Tile::new(
                    &self.context,
                    place,
                    self.settled.clone(),
                    Rc::clone(&self.opens),
                )
            });
            self.cards.borrow_mut().show(std::iter::empty(), |entry| {
                Card::new(&self.context, entry, self.settled.clone())
            });
            return;
        };
        if let Some(before) = before {
            self.follow_sent(&before, &now);
        }
        let (media, more) = now.grid();
        let count = media.len();
        let scale = self.context.scale();
        self.plan.set_in_line(of.is_line);
        self.plan.set_plan(
            match media[..] {
                [alone] => {
                    let (width, height) = fitted(alone);
                    Plan::Alone(width, height)
                }
                _ => Plan::Grid(count),
            },
            scale,
        );
        self.grid.set_visible(count > 0);
        let places: Vec<_> = media
            .into_iter()
            .enumerate()
            .map(|(at, file)| Place {
                all: Rc::clone(&now),
                file: file.clone(),
                alone: count == 1,
                more: if at + 1 == count { more } else { 0 },
            })
            .collect();
        let models = places.iter().map(|place| (place.file.id.clone(), place));
        self.tiles.borrow_mut().show(models, |place| {
            Tile::new(
                &self.context,
                place,
                self.settled.clone(),
                Rc::clone(&self.opens),
            )
        });
        let entries: Vec<_> = now
            .cards()
            .map(|file| Entry {
                all: Rc::clone(&now),
                message: of.id.clone(),
                file: file.clone(),
            })
            .collect();
        let models = entries.iter().map(|entry| (entry.file.id.clone(), entry));
        self.cards.borrow_mut().show(models, |entry| {
            Card::new(&self.context, entry, self.settled.clone())
        });
    }

    /// Once a message is sent its files have other names, and are what they were: they stay on
    /// show, and are not fetched back.
    fn follow_sent(&self, before: &Attached, now: &Attached) {
        if !before.is_sent_as(now) {
            return;
        }
        for (old, new) in before.files.iter().zip(&*now.files) {
            if old.id == new.id {
                continue;
            }
            let mut tiles = self.tiles.borrow_mut();
            if let Some((_, tile)) = tiles.shown().iter().find(|(id, _)| *id == old.id) {
                tile.is_sent_as(new);
            }
            tiles.rename(&old.id, new.id.clone());
            let mut cards = self.cards.borrow_mut();
            if let Some((_, card)) = cards.shown().iter().find(|(id, _)| *id == old.id) {
                card.is_sent_as(new);
            }
            cards.rename(&old.id, new.id.clone());
        }
    }
}

impl Drop for FileList {
    fn drop(&mut self) {
        self.context.viewer.follow(&self.root, Vec::new);
    }
}
