//! What there is to do when the data can't be read.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::storage::{self, LockedBy, Secret, StorageState, StorageStatus, Unlock};
use snowdrop_view::encryption::WhyLocked;
use snowdrop_view::gate::Offer;

use super::disclosure::disclosure;
use super::gate::Hall;
use super::start_fresh::StartFresh;
use super::{Card, Shown, actions};
use crate::controls::{Doer, Line, Segments, Tick, Variant, button, on_enter, set_busy};
use crate::dialogs::erase::not_deleted;
use crate::icon::Shape;
use crate::parts::muted_note;
use crate::passphrase::{labelled, secret_line};

/// The field for one of the ways to unlock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Recovery,
    Passphrase,
}

struct Form {
    root: gtk::Box,
    recovery: (gtk::Box, Line),
    passphrase: (gtk::Box, Line),
    choice: Segments<By>,
    remember: Tick,
    go_on: gtk::Button,
}

pub struct Locked {
    hall: Hall,
    card: Card,
    form: Form,
    by: Cell<By>,
    remembers: Rc<Cell<bool>>,
    again: gtk::Button,
    fresh: gtk::Button,
    offer: Offer,
    busy: Cell<bool>,
}

impl Form {
    fn new(status: StorageStatus, by: By, remembers: &Rc<Cell<bool>>) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["first-fields"])
            .build();
        let choices = [
            (By::Recovery, "Recovery key"),
            (By::Passphrase, "Passphrase"),
        ];
        let choice = Segments::new("Unlock method", &choices, by);
        choice.root.set_halign(gtk::Align::Start);
        choice
            .root
            .set_visible(status.methods.recovery && status.methods.passphrase);
        root.append(&choice.root);
        // What is typed is wiped with the field, though it can be read.
        let key = Line::new("Recovery key", "");
        key.text.set_buffer(&gtk::PasswordEntryBuffer::new());
        let recovery = (labelled("Recovery key", &key), key);
        let passphrase = secret_line("Passphrase");
        root.append(&recovery.0);
        root.append(&passphrase.0);
        let says = gtk::Label::new(Some("Remember on this device"));
        let on = Rc::clone(remembers);
        let remember = Tick::new("first-remember", &[says.upcast_ref()], move |now| {
            on.set(now);
        });
        remember.root.set_halign(gtk::Align::Start);
        remember.root.set_active(remembers.get());
        crate::parts::name(&remember.root, "Remember on this device");
        let go_on = button("Unlock", Variant::Primary);
        Self {
            root,
            recovery,
            passphrase,
            choice,
            remember,
            go_on,
        }
    }

    fn line(&self, by: By) -> &Line {
        match by {
            By::Recovery => &self.recovery.1,
            By::Passphrase => &self.passphrase.1,
        }
    }

    fn typed(&self, by: By) -> Option<Unlock> {
        let text = self.line(by).text.text();
        match by {
            // Spaces count, as when it was made.
            By::Passphrase => (!text.is_empty()).then(|| Unlock::Passphrase(Secret::new(&*text))),
            By::Recovery => {
                (!text.trim().is_empty()).then(|| Unlock::Recovery(Secret::new(&*text)))
            }
        }
    }
}

impl Locked {
    pub fn new(hall: &Hall, status: StorageStatus) -> Rc<Self> {
        let why = match status.state {
            StorageState::Locked(why) => Some(why),
            _ => None,
        };
        let offer = Offer::of(&status);
        let says = WhyLocked::of(why, offer == Offer::Unlock);
        let card = Card::new(Some(Shape::LockKeyhole), says.title, says.body);
        let by = if status.methods.recovery {
            By::Recovery
        } else {
            By::Passphrase
        };
        let remembers = Rc::new(Cell::new(why != Some(LockedBy::KeyringUnavailable)));
        let form = Form::new(status, by, &remembers);
        let again = button(
            says.again,
            if offer == Offer::TryAgain {
                Variant::Primary
            } else {
                Variant::Ghost
            },
        );
        let fresh = button(
            "Start fresh…",
            if offer == Offer::TryAgain {
                Variant::Ghost
            } else {
                Variant::Danger
            },
        );
        match offer {
            Offer::Unlock => {
                form.root.append(&card.error.0);
                form.root.append(&form.remember.root);
                form.root.append(&actions(&[&form.go_on, &again]));
                card.add(&form.root);
            }
            Offer::TryAgain => {
                card.add(&card.error.0);
                card.end_with(&[&again, &fresh]);
            }
            Offer::StartFresh { or_again } => {
                card.add(&card.error.0);
                again.set_visible(or_again);
                card.end_with(&[&fresh, &again]);
            }
        }
        let this = Rc::new(Self {
            hall: hall.clone(),
            card,
            form,
            by: Cell::new(by),
            remembers,
            again,
            fresh,
            offer,
            busy: Cell::default(),
        });
        this.listen();
        this.draw();
        this
    }

    fn listen(self: &Rc<Self>) {
        let with = Rc::downgrade(self);
        self.form.choice.on_change(move |by| {
            if let Some(this) = with.upgrade() {
                // What was typed was meant for the other field: a passphrase must never be read
                // as a recovery key can.
                this.form.line(this.by.replace(by)).text.set_text("");
                this.card.error.say(None);
                this.draw();
            }
        });
        for line in [&self.form.recovery.1, &self.form.passphrase.1] {
            let with = Rc::downgrade(self);
            line.on_change(move |_| {
                if let Some(this) = with.upgrade() {
                    this.draw();
                }
            });
        }
        let on = |act: fn(&Rc<Self>)| {
            let with = Rc::downgrade(self);
            move || {
                if let Some(this) = with.upgrade().filter(|this| !this.busy.get()) {
                    act(&this);
                }
            }
        };
        for (field, _) in [&self.form.recovery, &self.form.passphrase] {
            on_enter(field, on(Self::unlock));
        }
        let unlock = on(Self::unlock);
        self.form.go_on.connect_clicked(move |_| unlock());
        let again = on(Self::try_again);
        self.again.connect_clicked(move |_| again());
        let fresh = on(|this| this.hall.front.add(StartFresh::new(&this.hall)));
        self.fresh.connect_clicked(move |_| fresh());
    }

    fn draw(&self) {
        let by = self.by.get();
        self.form.recovery.0.set_visible(by == By::Recovery);
        self.form.passphrase.0.set_visible(by == By::Passphrase);
        self.form.go_on.set_sensitive(self.form.typed(by).is_some());
    }

    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        for button in [&self.form.go_on, &self.again, &self.fresh] {
            set_busy(button, busy);
        }
        for by in [By::Recovery, By::Passphrase] {
            self.form.line(by).text.set_editable(!busy);
        }
    }

    /// Once it worked this is not shown any more.
    fn wait_for(self: &Rc<Self>, work: impl Future<Output = Result<(), String>> + 'static) {
        self.set_busy(true);
        self.card.error.say(None);
        let this = Rc::clone(self);
        self.hall.spawn(async move {
            let done = work.await;
            this.set_busy(false);
            if let Err(why) = done {
                this.card.error.say(Some(&why));
            }
        });
    }

    fn unlock(self: &Rc<Self>) {
        if let Some(with) = self.form.typed(self.by.get()) {
            self.wait_for(self.hall.gate.unlock(with, self.remembers.get()));
        }
    }

    fn try_again(self: &Rc<Self>) {
        self.wait_for(self.hall.gate.check());
    }
}

impl Shown for Locked {
    fn root(&self) -> &gtk::Box {
        &self.card.root
    }

    fn first(&self) -> Option<gtk::Widget> {
        Some(match self.offer {
            Offer::Unlock => self.form.line(self.by.get()).text.clone().upcast(),
            Offer::TryAgain => self.again.clone().upcast(),
            Offer::StartFresh { .. } => self.fresh.clone().upcast(),
        })
    }
}

/// Nothing to unlock and nothing to set up: only a look whether it is still so.
pub struct Unusable {
    card: Card,
    again: gtk::Button,
}

impl Unusable {
    pub fn new(hall: &Hall, why: storage::Unusable) -> Self {
        let (shape, title, about) = match why {
            storage::Unusable::AlreadyRunning => (
                Shape::AppWindow,
                "Snowdrop is already open",
                "Only one copy of Snowdrop can run at a time, so its data stays consistent. Close \
                 the other window, then try again.",
            ),
            storage::Unusable::NoRamDir => (
                Shape::HardDrive,
                "No RAM-backed storage is available",
                "Snowdrop keeps signal-cli's working files in memory (never on disk, unencrypted) \
                 while it runs. This computer doesn't offer a RAM-backed temporary directory, so \
                 Snowdrop can't start safely.",
            ),
        };
        let card = Card::new(Some(shape), title, about);
        card.add(&card.error.0);
        let again = button("Try again", Variant::Primary);
        card.end_with(&[&again]);
        let (hall, error) = (hall.clone(), card.error.clone());
        again.connect_clicked(move |again| {
            if again.has_css_class("data-busy") {
                return;
            }
            set_busy(again, true);
            error.say(None);
            let (again, error) = (again.clone(), error.clone());
            let check = hall.gate.check();
            hall.spawn(async move {
                let checked = check.await;
                set_busy(&again, false);
                if let Err(why) = checked {
                    error.say(Some(&format!("Couldn’t check again: {why}")));
                }
            });
        });
        Self { card, again }
    }
}

impl Shown for Unusable {
    fn root(&self) -> &gtk::Box {
        &self.card.root
    }

    fn first(&self) -> Option<gtk::Widget> {
        Some(self.again.clone().upcast())
    }
}

/// Everything was erased.
pub struct Restart {
    card: Card,
    restart: Doer,
}

impl Restart {
    pub fn new(hall: &Hall, left: &[String]) -> Self {
        let about = "Your local data was erased. Snowdrop needs to restart once before it can be \
                     set up again.";
        let card = Card::new(None, "Restart Snowdrop to finish", about);
        if !left.is_empty() {
            card.add(&not_deleted(left));
        }
        card.add(&card.error.0);
        let restart = Doer::new(Shape::RotateCw, "Restart Snowdrop", Variant::Primary);
        card.end_with(&[&restart.button]);
        let (hall, error) = (hall.clone(), card.error.clone());
        restart.on_press(move |restart| {
            restart.set_busy(true);
            error.say(None);
            let (restart, error) = (restart.clone(), error.clone());
            let restarted = hall.gate.restart();
            hall.spawn(async move {
                // It stays busy until the app is gone.
                if let Err(why) = restarted.await {
                    restart.set_busy(false);
                    error.say(Some(&format!(
                        "Snowdrop couldn’t restart itself ({why}). Close it and open it again \
                         yourself."
                    )));
                }
            });
        });
        Self { card, restart }
    }
}

impl Shown for Restart {
    fn root(&self) -> &gtk::Box {
        &self.card.root
    }

    fn first(&self) -> Option<gtk::Widget> {
        Some(self.restart.button.clone().upcast())
    }
}

/// The storage is there, but it or the app in it does not open.
pub struct Failed {
    card: Card,
    again: gtk::Button,
}

impl Failed {
    pub fn new(hall: &Hall, why: &str) -> Self {
        let about = "Something went wrong while opening local storage. Try again — if it keeps \
                     happening, restarting Snowdrop may help.";
        let card = Card::new(None, "Snowdrop couldn’t open its encrypted storage", about);
        let details = muted_note(why);
        details.set_selectable(true);
        card.add(&disclosure("Details", &details));
        card.add(&details);
        let again = button("Try again", Variant::Primary);
        card.end_with(&[&again]);
        let hall = hall.clone();
        again.connect_clicked(move |again| {
            set_busy(again, true);
            hall.spawn(hall.gate.begin());
        });
        Self { card, again }
    }
}

impl Shown for Failed {
    fn root(&self) -> &gtk::Box {
        &self.card.root
    }

    fn first(&self) -> Option<gtk::Widget> {
        Some(self.again.clone().upcast())
    }
}
