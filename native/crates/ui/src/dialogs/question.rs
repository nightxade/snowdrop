//! Asks, then does what it asked about: the dialog stays until that went through, and says so if
//! it did not.

use std::cell::Cell;
use std::rc::Rc;

use gtk::accessible::State;
use gtk::prelude::*;
use snowdrop_core::stores::ui::Modal;
use snowdrop_view::dialog::{Question, answer};

use crate::context::Context;
use crate::controls::{Variant, button};
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::style::Mark;

pub struct Asking {
    context: Context,
    modal: Modal,
    frame: Frame,
    cancel: gtk::Button,
    confirm: gtk::Button,
    error: gtk::Label,
    danger: bool,
    busy: Cell<bool>,
}

impl Asking {
    pub fn new(context: &Context, modal: Modal) -> Option<Rc<Self>> {
        let question = Question::of(&context.app, &modal)?;
        let (role, variant) = if question.danger {
            (gtk::AccessibleRole::AlertDialog, Variant::Danger)
        } else {
            (gtk::AccessibleRole::Dialog, Variant::Primary)
        };
        let frame = Frame::new(Size::Small, role);
        let error = gtk::Label::builder()
            .css_classes(["error"])
            .wrap(true)
            .xalign(0.0)
            .accessible_role(gtk::AccessibleRole::Alert)
            .visible(false)
            .build();
        frame.body.append(&error);
        let cancel = button("Cancel", Variant::Ghost);
        let confirm = button(question.confirm, variant);
        frame.end_with(&[&cancel, &confirm]);
        let this = Rc::new(Self {
            context: context.clone(),
            modal,
            frame,
            cancel,
            confirm,
            error,
            danger: question.danger,
            busy: Cell::new(false),
        });
        this.draw(&question);
        let with = Rc::downgrade(&this);
        this.cancel.connect_clicked(move |_| {
            if let Some(this) = with.upgrade().filter(|this| !this.busy.get()) {
                dismiss(&this.context);
            }
        });
        let with = Rc::downgrade(&this);
        this.confirm.connect_clicked(move |_| {
            if let Some(this) = with.upgrade().filter(|this| !this.busy.get()) {
                this.go();
            }
        });
        Some(this)
    }

    fn draw(&self, question: &Question) {
        self.frame.say(&question.title, Some(&question.body));
        let busy = self.busy.get();
        self.confirm.set_label(if busy {
            question.busy
        } else {
            question.confirm
        });
        self.confirm.set_sensitive(!question.refused);
        for button in [&self.cancel, &self.confirm] {
            // Not disabled: the one with the focus keeps it.
            button.mark("busy", busy);
            button.update_state(&[State::Busy(busy)]);
        }
    }

    fn fail(&self, why: &str) {
        self.error.set_text(why);
        self.error.set_visible(!why.is_empty());
        if !why.is_empty() {
            let priority = gtk::AccessibleAnnouncementPriority::High;
            self.error.announce(why, priority);
        }
    }

    fn go(self: &Rc<Self>) {
        self.busy.set(true);
        self.fail("");
        self.refresh();
        let this = Rc::clone(self);
        let work = async move {
            let answered = answer(Rc::clone(&this.context.app), this.modal.clone()).await;
            this.busy.set(false);
            // Not a dialog that has taken its place.
            let is_open = this.context.app.stores.ui.get().modal() == Some(&this.modal);
            match answered {
                Ok(()) if is_open => dismiss(&this.context),
                Ok(()) => {}
                Err(why) => {
                    this.fail(&why);
                    this.refresh();
                }
            }
        };
        self.context.app.app().runtime.spawn(work).detach();
    }
}

impl Dialog for Asking {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    /// The safe choice, where the other takes something away.
    fn first(&self) -> gtk::Widget {
        let first = if self.danger {
            &self.cancel
        } else {
            &self.confirm
        };
        first.clone().upcast()
    }

    fn refresh(&self) -> bool {
        let question = Question::of(&self.context.app, &self.modal);
        if let Some(question) = &question {
            self.draw(question);
        }
        // While it is being done, what it was about may go.
        question.is_some() || self.busy.get()
    }

    fn is_busy(&self) -> bool {
        self.busy.get()
    }
}
