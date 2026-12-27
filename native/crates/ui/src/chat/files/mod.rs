//! The files of a message: pictures and videos in a grid, a card for each of the others.

mod card;
mod plan;
mod tile;

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_view::{Attached, Offer, fitted};

use super::Here;
use crate::context::Context;
use crate::icon::Shape;
use crate::keyed::Keyed;
use card::{Card, Entry};
use plan::{Plan, Planned};
use tile::{Place, Tile};

pub struct FileList {
    pub root: gtk::Box,
    context: Context,
    plan: Planned,
    grid: gtk::Box,
    tiles: RefCell<Keyed<String, Tile>>,
    cards: RefCell<Keyed<String, Card>>,
    settled: Settled,
    shown: RefCell<Option<Rc<Attached>>>,
}

/// Hears when the buttons of a file are others than before, and whether the one with the focus is
/// among those that went.
#[derive(Clone)]
pub struct Settled(pub Rc<dyn Fn(bool)>);

impl Settled {
    fn around(&self, root: &gtk::Box, change: impl FnOnce()) {
        let has_focus = || {
            let window = root.root().and_downcast::<gtk::Window>();
            let focus = window.and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
            // One that is hidden may still have it for now.
            focus.is_some_and(|focus| focus.is_ancestor(root) && focus.is_mapped())
        };
        let had = has_focus();
        change();
        (self.0)(had && !has_focus());
    }
}

const fn offer_icon(offer: Offer) -> Shape {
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
        Self {
            root,
            context: here.context.clone(),
            plan,
            tiles: RefCell::new(Keyed::new(grid.clone())),
            grid,
            cards: RefCell::new(Keyed::new(cards)),
            settled,
            shown: RefCell::default(),
        }
    }

    pub fn draw(&self, now: Option<&Attached>) {
        let now = now.map(|now| Rc::new(now.clone()));
        let before = self.shown.replace(now.clone());
        self.root.set_visible(now.is_some());
        let Some(now) = now else {
            self.tiles.borrow_mut().show(std::iter::empty(), |place| {
                Tile::new(&self.context, place, self.settled.clone())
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
            Tile::new(&self.context, place, self.settled.clone())
        });
        let entries: Vec<_> = now
            .cards()
            .map(|file| Entry {
                all: Rc::clone(&now),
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
        if !before.pending || now.pending || before.files.len() != now.files.len() {
            return;
        }
        for (old, new) in before.files.iter().zip(&*now.files) {
            if old.id == new.id || old.content_type != new.content_type {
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
