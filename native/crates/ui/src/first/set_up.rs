//! The first start: how the key to the data is kept.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::storage::{Secret, StorageStatus};
use snowdrop_view::encryption::{Purpose, keyring_name};
use snowdrop_view::gate::Keyring;

use super::disclosure::disclosure;
use super::gate::Hall;
use super::{Card, Shown, actions, said};
use crate::controls::{Variant, button, on_enter, set_busy};
use crate::icon::{Icon, Shape};
use crate::parts::muted_note;
use crate::passphrase::NewPassphrase;

const ABOUT: &str = "Snowdrop encrypts your keys, sessions, contacts and message history on this \
                     computer.";
const PLAIN_COPY: &str = " Snowdrop found an earlier, unencrypted copy of your data; it will be \
                          encrypted and the plaintext copy removed.";
const HOW_TO: &str = "https://wiki.archlinux.org/title/GNOME/Keyring";

pub struct SetUp {
    hall: Hall,
    card: Card,
    /// What is going on.
    status: gtk::Label,
    /// Why there is no keyring to use.
    without: gtk::Label,
    with_keyring: gtk::Box,
    in_keyring: gtk::Button,
    other_way: gtk::Button,
    passphrase: Rc<NewPassphrase>,
    form: gtk::Box,
    with_passphrase: gtk::Button,
    busy: Cell<bool>,
    watching: Cell<Option<Subscription>>,
}

impl SetUp {
    pub fn new(hall: &Hall, storage: StorageStatus) -> Rc<Self> {
        let about = [
            ABOUT,
            if storage.has_plain_copy {
                PLAIN_COPY
            } else {
                ""
            },
        ]
        .concat();
        let card = Card::new(None, "Protect your data", &about);
        card.add(&card.error.0);
        let status = muted_note("Checking for a keyring…");
        status.set_accessible_role(gtk::AccessibleRole::Status);
        card.add(&status);
        let without = muted_note("");
        card.add(&without);

        let with_keyring = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["first-method"])
            .build();
        let heading = gtk::Box::builder()
            .css_classes(["first-method-row"])
            .build();
        let icon = gtk::Box::builder()
            .css_classes(["first-method-icon"])
            .valign(gtk::Align::Center)
            .build();
        let shield = Icon::new(Shape::ShieldCheck, 16);
        shield.set_hexpand(true);
        icon.append(&shield);
        heading.append(&icon);
        let kept = format!("The key is kept in {}.", keyring_name(storage.keyring_kind));
        let kept = said("first-method-name", &kept);
        kept.set_hexpand(true);
        heading.append(&kept);
        with_keyring.append(&heading);
        let in_keyring = button("Continue", Variant::Primary);
        with_keyring.append(&actions(&[&in_keyring]));
        card.add(&with_keyring);

        let form = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["passphrase"])
            .build();
        let with_passphrase = button("Continue", Variant::Primary);
        let no = with_passphrase.downgrade();
        let passphrase = NewPassphrase::new("Passphrase", Purpose::SetUp, move |has_problem| {
            if let Some(button) = no.upgrade() {
                button.set_sensitive(!has_problem);
            }
        });
        form.append(&passphrase.root);
        form.append(&hint(hall));
        form.append(&actions(&[&with_passphrase]));
        let other_way = disclosure("Use a passphrase instead of the keyring", &form);
        card.add(&other_way);
        card.add(&form);

        let this = Rc::new(Self {
            hall: hall.clone(),
            card,
            status,
            without,
            with_keyring,
            in_keyring,
            other_way,
            passphrase,
            form,
            with_passphrase,
            busy: Cell::default(),
            watching: Cell::default(),
        });
        this.listen();
        hall.spawn(hall.gate.look_for_keyring());
        this
    }

    fn listen(self: &Rc<Self>) {
        let with = Rc::downgrade(self);
        self.in_keyring.connect_clicked(move |_| {
            if let Some(this) = with.upgrade() {
                this.go(None);
            }
        });
        let with = Rc::downgrade(self);
        let go = move || {
            let this = with.upgrade().filter(|this| !this.busy.get());
            if let Some((this, secret)) = this.and_then(|this| {
                let secret = this.passphrase.take()?;
                Some((this, secret))
            }) {
                this.go(Some(secret));
            }
        };
        on_enter(&self.passphrase.root, go.clone());
        self.with_passphrase.connect_clicked(move |_| go());
        let with = Rc::downgrade(self);
        let watching = self
            .hall
            .gate
            .keyring()
            .watch(Clone::clone, move |keyring| {
                if let Some(this) = with.upgrade() {
                    this.draw(*keyring);
                }
            });
        self.watching.set(Some(watching));
    }

    fn draw(self: &Rc<Self>, keyring: Keyring) {
        if self.busy.get() {
            return;
        }
        let is_there = keyring == Keyring::There;
        self.status.set_visible(keyring == Keyring::Looking);
        self.with_keyring.set_visible(is_there);
        self.other_way.set_visible(is_there);
        self.form
            .set_visible(matches!(keyring, Keyring::NotThere | Keyring::Unknown));
        self.without.set_visible(self.form.get_visible());
        self.without.set_text(if keyring == Keyring::Unknown {
            "Snowdrop couldn’t check for a keyring on this system, so it can’t unlock \
             automatically. Use a passphrase instead, or restart Snowdrop to try again."
        } else {
            "No keyring was found on this system, so Snowdrop can’t unlock automatically. Install \
             one, or use a passphrase instead."
        });
        // It is not on the screen yet the first time.
        let this = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(first) = this.upgrade().and_then(|this| this.first()) {
                first.grab_focus();
            }
        });
    }

    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        self.passphrase.set_busy(busy);
        for button in [&self.in_keyring, &self.with_passphrase] {
            button.set_label(if busy { "Setting up…" } else { "Continue" });
            set_busy(button, busy);
        }
        self.status.set_visible(busy);
    }

    fn go(self: &Rc<Self>, passphrase: Option<Secret>) {
        if self.busy.get() {
            return;
        }
        self.set_busy(true);
        self.card.error.say(None);
        self.status.set_text(if passphrase.is_none() {
            "Setting up encrypted storage. Check for a keyring unlock prompt."
        } else {
            "Setting up encrypted storage…"
        });
        let (this, work) = (Rc::clone(self), self.hall.gate.set_up(passphrase));
        self.hall.spawn(async move {
            // Once it is done this is not shown any more.
            if let Err(why) = work.await {
                this.set_busy(false);
                this.card.error.say(Some(&why));
            } else {
                this.passphrase.clear();
            }
        });
    }
}

fn hint(hall: &Hall) -> gtk::Label {
    let hint = muted_note("");
    hint.set_markup(&format!(
        "Snowdrop will ask for this passphrase every time it starts. <a href=\"{HOW_TO}\">\
         Installing a keyring</a> lets Snowdrop unlock automatically instead."
    ));
    hint.add_css_class("first-hint");
    let open_link: Weak<dyn Fn(&str)> = Rc::downgrade(&hall.open_link);
    hint.connect_activate_link(move |_, link| {
        if let Some(open) = open_link.upgrade() {
            open(link);
        }
        glib::Propagation::Stop
    });
    hint
}

impl Shown for SetUp {
    fn root(&self) -> &gtk::Box {
        &self.card.root
    }

    fn first(&self) -> Option<gtk::Widget> {
        if self.with_keyring.get_visible() {
            Some(self.in_keyring.clone().upcast())
        } else if self.form.get_visible() {
            Some(self.passphrase.first().clone().upcast())
        } else {
            None
        }
    }
}
