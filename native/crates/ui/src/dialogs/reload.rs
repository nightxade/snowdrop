//! Asks before the app starts over on another connection.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;

use crate::context::Context;
use crate::controls::{Alert, Variant, button, set_busy};
use crate::modal::{Dialog, Frame, Size};

pub struct Reload {
    context: Context,
    frame: Frame,
    error: Alert,
    cancel: gtk::Button,
    go_on: gtk::Button,
    busy: Cell<bool>,
}

impl Reload {
    pub fn new(context: &Context) -> Rc<Self> {
        let frame = Frame::new(Size::Small, gtk::AccessibleRole::Dialog);
        frame.say("Reload Snowdrop?", Some(context.connection.now().question));
        let error = Alert::new();
        frame.body.append(&error.0);
        let cancel = button("Cancel", Variant::Ghost);
        let go_on = button("Reload now", Variant::Primary);
        frame.end_with(&[&cancel, &go_on]);
        let this = Rc::new(Self {
            context: context.clone(),
            frame,
            error,
            cancel,
            go_on,
            busy: Cell::default(),
        });
        let with = Rc::downgrade(&this);
        this.cancel.connect_clicked(move |_| {
            let this = with.upgrade().filter(|this| !this.busy.get());
            if let Some(this) = this.filter(|this| !this.turn_back()) {
                this.context.over.close();
            }
        });
        let with = Rc::downgrade(&this);
        this.go_on.connect_clicked(move |_| {
            if let Some(this) = with.upgrade().filter(|this| !this.busy.get()) {
                this.go();
            }
        });
        this
    }

    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        self.go_on
            .set_label(if busy { "Reloading…" } else { "Reload now" });
        for button in [&self.cancel, &self.go_on] {
            set_busy(button, busy);
        }
    }

    fn go(self: &Rc<Self>) {
        self.set_busy(true);
        self.error.say(None);
        let (this, applied) = (Rc::clone(self), self.context.connection.apply());
        let work = async move {
            match applied.await {
                // It stays busy until the app is gone.
                Ok(()) => (this.context.start_over)(),
                Err(why) => {
                    this.set_busy(false);
                    this.error.say(Some(&why));
                    if this.context.connection.is_cut_off() {
                        this.cancel.set_label("Cancel and reconnect");
                    }
                }
            }
        };
        self.context.app.app().runtime.spawn(work).detach();
    }
}

impl Dialog for Reload {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.cancel.clone().upcast()
    }

    fn refresh(&self) -> bool {
        true
    }

    fn is_busy(&self) -> bool {
        self.busy.get()
    }

    /// Once the running connection was stopped, only starting over brings it back.
    fn turn_back(&self) -> bool {
        let is_cut_off = self.context.connection.is_cut_off();
        if is_cut_off {
            self.set_busy(true);
            (self.context.start_over)();
        }
        is_cut_off
    }
}
