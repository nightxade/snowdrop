//! Erases what can't be opened, once the user has typed so.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_view::settings::encryption::ERASE;

use super::gate::Hall;
use crate::controls::{Alert, Line, Variant, button, set_busy};
use crate::modal::{Dialog, Frame, Size};
use crate::parts::bullets;
use crate::passphrase::labelled;

const WHAT: [&str; 2] = [
    "<b>Comes back:</b> your Signal identity on this computer, as a new linked device, plus \
     contacts and groups synced from your phone.",
    "<b>Gone:</b> this computer’s copy of your message history, and Snowdrop’s own data — \
     settings, spaces/folders, drafts, keyword alerts, and contact notes and pronouns.",
];

pub struct StartFresh {
    hall: Hall,
    frame: Frame,
    typed: Line,
    error: Alert,
    cancel: gtk::Button,
    erase: gtk::Button,
    busy: Cell<bool>,
}

impl StartFresh {
    pub fn new(hall: &Hall) -> Rc<Self> {
        let frame = Frame::new(Size::Small, gtk::AccessibleRole::Dialog);
        let about = "This erases this computer’s encrypted data for good. You’ll re-link to your \
                     phone.";
        frame.say("Start fresh?", Some(about));
        let label = format!("Type {ERASE} to confirm");
        let typed = Line::new(&label, "");
        let error = Alert::new();
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["recovery"])
            .build();
        column.append(&bullets(&WHAT));
        column.append(&labelled(&label, &typed));
        column.append(&error.0);
        frame.body.append(&column);
        let cancel = button("Cancel", Variant::Ghost);
        let erase = button("Erase and start fresh", Variant::Danger);
        erase.set_sensitive(false);
        frame.end_with(&[&cancel, &erase]);
        let this = Rc::new(Self {
            hall: hall.clone(),
            frame,
            typed,
            error,
            cancel,
            erase,
            busy: Cell::default(),
        });
        let with = Rc::downgrade(&this);
        this.cancel.connect_clicked(move |_| {
            if let Some(this) = with.upgrade().filter(|this| !this.busy.get()) {
                this.hall.front.close();
            }
        });
        let with = Rc::downgrade(&this);
        let go = move || {
            if let Some(this) = with.upgrade().filter(|this| !this.busy.get()) {
                this.go();
            }
        };
        this.erase.connect_clicked(move |_| go());
        let with = Rc::downgrade(&this);
        this.typed.on_change(move |typed| {
            if let Some(this) = with.upgrade() {
                this.erase.set_sensitive(typed == ERASE);
                this.error.say(None);
            }
        });
        this
    }

    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        self.typed.text.set_editable(!busy);
        for button in [&self.cancel, &self.erase] {
            set_busy(button, busy);
        }
    }

    fn go(self: &Rc<Self>) {
        self.set_busy(true);
        self.error.say(None);
        let (this, erased) = (Rc::clone(self), self.hall.gate.start_fresh());
        self.hall.spawn(async move {
            // Another screen closes this one when it worked.
            let erased = erased.await;
            this.set_busy(false);
            if let Err(why) = erased {
                this.error.say(Some(&why));
            }
        });
    }
}

impl Dialog for StartFresh {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.typed.text.clone().upcast()
    }

    fn refresh(&self) -> bool {
        true
    }

    fn is_busy(&self) -> bool {
        self.busy.get()
    }
}
