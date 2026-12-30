//! There is another Snowdrop on this computer: what it has can be brought over.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::old_app::{Brought, Copied};
use snowdrop_core::storage::Methods;
use snowdrop_view::bringing_over as words;
use snowdrop_view::gate::NotBrought;

use super::gate::Hall;
use super::secrets::Secrets;
use super::{Card, Shown, said};
use crate::controls::{Variant, button, set_busy};
use crate::icon::Shape;
use crate::meter::Meter;
use crate::parts::muted_note;

pub struct Offering {
    hall: Hall,
    ways: Methods,
    card: Card,
    /// Shown once the key is only to be had from the user.
    form: gtk::Box,
    secrets: Rc<Secrets>,
    copying: gtk::Box,
    meter: Meter,
    so_far: gtk::Label,
    bring: gtk::Button,
    go_without: gtk::Button,
    is_busy: Cell<bool>,
    watching: Cell<Option<Subscription>>,
}

impl Offering {
    pub fn new(hall: &Hall, ways: Methods) -> Rc<Self> {
        let card = Card::new(Some(Shape::MessageSquare), words::TITLE, words::ABOUT);
        card.add(&muted_note(words::ONLY_NOW));

        let form = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["first-fields"])
            .visible(!ways.keyring)
            .build();
        form.append(&said("first-lede", words::LOCKED));
        let secrets = Secrets::new(ways);
        for part in &secrets.parts {
            form.append(part);
        }
        card.add(&form);

        let copying = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["first-waiting"])
            .visible(false)
            .build();
        let meter = Meter::of_progress("Bringing over your chats");
        meter.root.set_visible(true);
        let so_far = said("first-so-far", "");
        copying.append(&meter.root);
        copying.append(&so_far);
        card.add(&copying);

        card.add(&card.error.0);
        let bring = button(words::DO_IT, Variant::Primary);
        let go_without = button(words::GO_WITHOUT, Variant::Ghost);
        card.end_with(&[&bring, &go_without]);
        let this = Rc::new(Self {
            hall: hall.clone(),
            ways,
            card,
            form,
            secrets,
            copying,
            meter,
            so_far,
            bring,
            go_without,
            is_busy: Cell::default(),
            watching: Cell::default(),
        });
        this.listen();
        this.draw();
        this
    }

    fn listen(self: &Rc<Self>) {
        let on = |act: fn(&Rc<Self>)| {
            let with = Rc::downgrade(self);
            move || {
                if let Some(this) = with.upgrade().filter(|this| !this.is_busy.get()) {
                    act(&this);
                }
            }
        };
        let bring = on(Self::bring_over);
        self.secrets.on_enter(bring.clone());
        self.bring.connect_clicked(move |_| bring());
        let leave = on(|this| this.hall.spawn(this.hall.gate.go_on()));
        self.go_without.connect_clicked(move |_| leave());
        self.secrets.on_typing(on(|this| this.draw()));
        self.secrets.on_choice(on(|this| {
            this.card.error.say(None);
            this.draw();
        }));
        let with = Rc::downgrade(self);
        let watching = self.hall.gate.copied().watch(Clone::clone, move |copied| {
            if let Some(this) = with.upgrade() {
                this.tell(*copied);
            }
        });
        self.watching.set(Some(watching));
    }

    #[allow(clippy::cast_precision_loss, reason = "a share of a bar")]
    fn tell(&self, copied: Copied) {
        self.so_far.set_text(&words::how_far(copied));
        let of = copied.of.max(1) as f64;
        self.meter.fill(copied.messages as f64 / of);
    }

    fn is_asking(&self) -> bool {
        self.form.is_visible()
    }

    fn draw(&self) {
        let is_ready = !self.is_asking() || self.secrets.typed().is_some();
        self.bring.set_sensitive(is_ready);
    }

    fn set_busy(&self, busy: bool) {
        self.is_busy.set(busy);
        set_busy(&self.bring, busy);
        self.go_without.set_sensitive(!busy);
        self.secrets.set_editable(!busy);
        self.copying.set_visible(busy);
    }

    fn bring_over(self: &Rc<Self>) {
        let typed = if self.is_asking() {
            match self.secrets.typed() {
                Some(typed) => Some(typed),
                None => return,
            }
        } else {
            None
        };
        self.card.error.say(None);
        self.set_busy(true);
        let this = Rc::clone(self);
        let done = self.hall.gate.bring_over(self.ways, typed);
        self.hall.spawn(async move {
            // Once it worked this is not shown any more.
            let Err(why) = done.await else { return };
            this.set_busy(false);
            match why {
                NotBrought::Because(why) => this.card.error.say(Some(&why)),
                NotBrought::AskForSecret => {
                    this.form.set_visible(true);
                    this.secrets.field().grab_focus();
                }
            }
            this.draw();
        });
    }
}

impl Shown for Offering {
    fn root(&self) -> &gtk::Box {
        &self.card.root
    }

    fn first(&self) -> Option<gtk::Widget> {
        Some(if self.is_asking() {
            self.secrets.field()
        } else {
            self.bring.clone().upcast()
        })
    }
}

/// Everything is here.
pub struct Done {
    card: Card,
    go_on: gtk::Button,
}

impl Done {
    pub fn new(hall: &Hall, brought: Brought) -> Self {
        let shape = Some(Shape::MessageSquare);
        let card = Card::new(shape, words::DONE_TITLE, &words::what_came(brought));
        card.add(&said("first-lede", words::DONE));
        let go_on = button(words::GO_ON, Variant::Primary);
        card.end_with(&[&go_on]);
        let hall = hall.clone();
        go_on.connect_clicked(move |_| hall.spawn(hall.gate.go_on()));
        Self { card, go_on }
    }
}

impl Shown for Done {
    fn root(&self) -> &gtk::Box {
        &self.card.root
    }

    fn first(&self) -> Option<gtk::Widget> {
        Some(self.go_on.clone().upcast())
    }
}
