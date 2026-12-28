//! Offers a recovery key once the data is protected, and shows it.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;

use super::gate::Hall;
use super::{Card, Shown};
use crate::controls::{Doer, Variant, button, set_busy};
use crate::downloads;
use crate::icon::Shape;
use crate::recovery::RecoveryKey;

const WHY: &str = "If you switch keyrings or reinstall, this lets Snowdrop unlock your data. \
                   Without one, you’d have to re-link and would lose this computer’s message \
                   history and your Snowdrop settings.";
const SAVE: &str = "Save this somewhere safe. Anyone with it — and access to this computer’s data \
                    — could unlock it, so keep it as carefully as a password.";

pub struct Offering {
    hall: Hall,
    root: gtk::Box,
    offer: Card,
    create: Doer,
    skip: gtk::Button,
    /// The key that was made, until the user is done with it.
    made: RefCell<Option<(Card, Rc<RecoveryKey>)>>,
}

impl Offering {
    pub fn new(hall: &Hall) -> Rc<Self> {
        let offer = Card::new(None, "Create a recovery key?", WHY);
        offer.add(&offer.error.0);
        let create = Doer::new(Shape::KeyRound, "Create recovery key", Variant::Primary);
        let skip = button("Skip for now", Variant::Ghost);
        offer.end_with(&[&create.button, &skip]);
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        root.append(&offer.root);
        let this = Rc::new(Self {
            hall: hall.clone(),
            root,
            offer,
            create,
            skip,
            made: RefCell::default(),
        });
        let with = Rc::downgrade(&this);
        this.create.on_press(move |_| {
            if let Some(this) = with.upgrade() {
                this.make();
            }
        });
        let with = Rc::downgrade(&this);
        this.skip.connect_clicked(move |_| {
            if let Some(this) = with.upgrade().filter(|this| !this.create.is_busy()) {
                this.hall.spawn(this.hall.gate.skip_recovery());
            }
        });
        this
    }

    fn set_busy(&self, busy: bool) {
        self.create.set_busy(busy);
        set_busy(&self.skip, busy);
    }

    fn make(self: &Rc<Self>) {
        self.set_busy(true);
        self.offer.error.say(None);
        let (this, making) = (Rc::clone(self), self.hall.gate.create_recovery());
        self.hall.spawn(async move {
            let made = making.await;
            this.set_busy(false);
            match made {
                Ok(key) => this.show(&key),
                Err(why) => this.offer.error.say(Some(&why)),
            }
        });
    }

    fn show(self: &Rc<Self>, key: &snowdrop_core::storage::Secret) {
        let (gate, downloads) = (self.hall.gate.clone(), Rc::clone(&self.hall.downloads));
        let reveal = RecoveryKey::new(
            gate.runtime().clone(),
            key,
            move |name, media| Box::pin(downloads::write(&downloads, Some(name), media)),
            move || Box::pin(gate.confirm_recovery()),
        );
        let card = Card::new(None, "Your recovery key", SAVE);
        card.add(&reveal.root);
        let with = Rc::downgrade(self);
        reveal.discard.connect_clicked(move |_| {
            // It is optional here: one can be made again, or none.
            if let Some(this) = with.upgrade() {
                this.go_back();
            }
        });
        self.offer.root.set_visible(false);
        self.root.append(&card.root);
        reveal.first().grab_focus();
        self.made.replace(Some((card, reveal)));
    }

    fn go_back(&self) {
        let made = self.made.take();
        self.offer.root.set_visible(true);
        self.create.button.grab_focus();
        if let Some((card, _)) = made {
            self.root.remove(&card.root);
        }
    }
}

impl Shown for Offering {
    fn root(&self) -> &gtk::Box {
        &self.root
    }

    fn first(&self) -> Option<gtk::Widget> {
        Some(self.create.button.clone().upcast())
    }
}
