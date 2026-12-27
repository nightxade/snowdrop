//! Sets the passphrase that unlocks the app.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_view::encryption::Purpose;
use snowdrop_view::settings::encryption::Encryption;

use crate::context::Context;
use crate::controls::{Alert, Variant, button, on_enter, set_busy};
use crate::modal::{Dialog, Frame, Size};
use crate::passphrase::NewPassphrase;

pub struct SetPassphrase {
    context: Context,
    encryption: Encryption,
    frame: Frame,
    fields: Rc<NewPassphrase>,
    error: Alert,
    cancel: gtk::Button,
    save: gtk::Button,
    busy: Cell<bool>,
}

impl SetPassphrase {
    pub fn new(context: &Context, encryption: &Encryption, has_one: bool) -> Rc<Self> {
        let frame = Frame::new(Size::Small, gtk::AccessibleRole::Dialog);
        let title = if has_one {
            "Change passphrase"
        } else {
            "Add a passphrase"
        };
        let about = "Snowdrop will ask for this passphrase every time it starts.";
        frame.say(title, Some(about));
        let cancel = button("Cancel", Variant::Ghost);
        let save = button("Save", Variant::Primary);
        let to = save.clone();
        let fields = NewPassphrase::new("New passphrase", Purpose::Unlock, move |is_wrong| {
            to.set_sensitive(!is_wrong);
        });
        let error = Alert::new();
        frame.body.append(&fields.root);
        frame.body.append(&error.0);
        frame.end_with(&[&cancel, &save]);
        let this = Rc::new(Self {
            context: context.clone(),
            encryption: encryption.clone(),
            frame,
            fields,
            error,
            cancel,
            save,
            busy: Cell::default(),
        });
        let with = Rc::downgrade(&this);
        this.cancel.connect_clicked(move |_| {
            if let Some(this) = with.upgrade().filter(|this| !this.busy.get()) {
                this.context.over.close();
            }
        });
        let with = Rc::downgrade(&this);
        let go = move || {
            if let Some(this) = with.upgrade().filter(|this| !this.busy.get()) {
                this.go();
            }
        };
        on_enter(&this.frame.body, go.clone());
        this.save.connect_clicked(move |_| go());
        this
    }

    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        self.fields.set_busy(busy);
        for button in [&self.cancel, &self.save] {
            set_busy(button, busy);
        }
    }

    fn go(self: &Rc<Self>) {
        let Some(passphrase) = self.fields.take() else {
            self.save.set_sensitive(false);
            return;
        };
        self.set_busy(true);
        self.error.say(None);
        let set = self.encryption.set_passphrase(Some(passphrase));
        let this = Rc::clone(self);
        let work = async move {
            let done = set.await;
            this.set_busy(false);
            match done {
                Ok(()) => {
                    this.fields.clear();
                    this.context.over.close();
                }
                Err(why) => this.error.say(Some(&why)),
            }
        };
        self.context.app.app().runtime.spawn(work).detach();
    }
}

impl Dialog for SetPassphrase {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.fields.first().clone().upcast()
    }

    fn refresh(&self) -> bool {
        true
    }

    fn is_busy(&self) -> bool {
        self.busy.get()
    }
}
