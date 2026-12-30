//! The fields to unlock something with: a recovery key or a passphrase, one of them at a time.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::storage::{Methods, Secret, Unlock};

use crate::controls::{Line, Segments, on_enter};
use crate::passphrase::{labelled, secret_line};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Recovery,
    Passphrase,
}

pub struct Secrets {
    /// The choice between the fields, and the fields.
    pub parts: [gtk::Widget; 3],
    recovery: (gtk::Box, Line),
    passphrase: (gtk::Box, Line),
    choice: Segments<By>,
    by: Cell<By>,
    changed: RefCell<Option<Box<dyn Fn()>>>,
    chosen: RefCell<Option<Box<dyn Fn()>>>,
}

impl Secrets {
    pub fn new(methods: Methods) -> Rc<Self> {
        let by = if methods.recovery {
            By::Recovery
        } else {
            By::Passphrase
        };
        let choices = [
            (By::Recovery, "Recovery key"),
            (By::Passphrase, "Passphrase"),
        ];
        let choice = Segments::new("Unlock method", &choices, by);
        choice.root.set_halign(gtk::Align::Start);
        choice
            .root
            .set_visible(methods.recovery && methods.passphrase);
        // What is typed is wiped with the field, though it can be read.
        let key = Line::new("Recovery key", "");
        key.text.set_buffer(&gtk::PasswordEntryBuffer::new());
        let recovery = (labelled("Recovery key", &key), key);
        let passphrase = secret_line("Passphrase");
        let parts = [
            choice.root.clone().upcast(),
            recovery.0.clone().upcast(),
            passphrase.0.clone().upcast(),
        ];
        let this = Rc::new(Self {
            parts,
            recovery,
            passphrase,
            choice,
            by: Cell::new(by),
            changed: RefCell::default(),
            chosen: RefCell::default(),
        });
        this.listen();
        this.draw();
        this
    }

    fn listen(self: &Rc<Self>) {
        let with = Rc::downgrade(self);
        self.choice.on_change(move |by| {
            if let Some(this) = with.upgrade() {
                // What was typed was meant for the other field: a passphrase must never be read
                // as a recovery key can.
                this.line(this.by.replace(by)).text.set_text("");
                this.draw();
                if let Some(chosen) = &*this.chosen.borrow() {
                    chosen();
                }
            }
        });
        for line in [&self.recovery.1, &self.passphrase.1] {
            let with = Rc::downgrade(self);
            line.on_change(move |_| {
                let this = with.upgrade();
                if let Some(this) = this
                    && let Some(changed) = &*this.changed.borrow()
                {
                    changed();
                }
            });
        }
    }

    fn draw(&self) {
        let by = self.by.get();
        self.recovery.0.set_visible(by == By::Recovery);
        self.passphrase.0.set_visible(by == By::Passphrase);
    }

    fn line(&self, by: By) -> &Line {
        match by {
            By::Recovery => &self.recovery.1,
            By::Passphrase => &self.passphrase.1,
        }
    }

    /// Once more or less is typed.
    pub fn on_typing(&self, does: impl Fn() + 'static) {
        self.changed.replace(Some(Box::new(does)));
    }

    /// Once the user goes to the other field.
    pub fn on_choice(&self, does: impl Fn() + 'static) {
        self.chosen.replace(Some(Box::new(does)));
    }

    pub fn on_enter(&self, does: impl Fn() + Clone + 'static) {
        for (field, _) in [&self.recovery, &self.passphrase] {
            on_enter(field, does.clone());
        }
    }

    /// `None` until there is something.
    pub fn typed(&self) -> Option<Unlock> {
        let by = self.by.get();
        let text = self.line(by).text.text();
        match by {
            // Spaces count, as when it was made.
            By::Passphrase => (!text.is_empty()).then(|| Unlock::Passphrase(Secret::new(&*text))),
            By::Recovery => {
                (!text.trim().is_empty()).then(|| Unlock::Recovery(Secret::new(&*text)))
            }
        }
    }

    pub fn set_editable(&self, editable: bool) {
        for by in [By::Recovery, By::Passphrase] {
            self.line(by).text.set_editable(editable);
        }
    }

    /// The field that is shown.
    pub fn field(&self) -> gtk::Widget {
        self.line(self.by.get()).text.clone().upcast()
    }
}
