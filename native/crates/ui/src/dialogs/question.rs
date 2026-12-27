//! Asks, then does what it asked about: the dialog stays until that went through, and says so if
//! it did not.

use std::cell::Cell;
use std::rc::Rc;

use gtk::accessible::State;
use gtk::prelude::*;
use snowdrop_core::stores::ui::{MessageDialog, Modal};
use snowdrop_view::dialog::{About, Question, answer};

use crate::context::Context;
use crate::controls::{Variant, button};
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::parts::key_caps;
use crate::style::Mark;

pub struct Asking {
    context: Context,
    modal: Modal,
    frame: Frame,
    cancel: gtk::Button,
    confirm: gtk::Button,
    error: gtk::Label,
    /// The button that takes nothing away has the focus.
    careful: bool,
    about: Option<Excerpt>,
    busy: Cell<bool>,
}

/// The message it is about.
struct Excerpt {
    author: gtk::Label,
    text: gtk::Label,
}

impl Excerpt {
    /// How many lines of the message there are.
    const LINES: i32 = 4;

    fn new(body: &gtk::Box) -> Self {
        let author = crate::parts::line("excerpt-author");
        let text = gtk::Label::builder()
            .css_classes(["excerpt-text"])
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(Self::LINES)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["excerpt"])
            .accessible_role(gtk::AccessibleRole::BlockQuote)
            .build();
        root.append(&author);
        root.append(&text);
        body.append(&root);
        Self { author, text }
    }

    fn draw(&self, about: &About) {
        self.author.set_visible(about.author.is_some());
        self.author
            .set_text(about.author.as_deref().unwrap_or_default());
        self.text.set_text(&about.text);
    }
}

fn tip() -> gtk::Box {
    let tip = gtk::Box::builder().css_classes(["tip", "line"]).build();
    tip.append(&gtk::Label::new(Some("Tip: hold")));
    tip.append(&key_caps("Ctrl+Shift"));
    tip.append(&gtk::Label::new(Some("while deleting to skip this.")));
    tip
}

impl Asking {
    pub fn new(context: &Context, modal: Modal) -> Option<Rc<Self>> {
        let question = Question::of(&context.app, &modal)?;
        let role = if question.danger || question.about.is_some() {
            gtk::AccessibleRole::AlertDialog
        } else {
            gtk::AccessibleRole::Dialog
        };
        let variant = if question.danger {
            Variant::Danger
        } else {
            Variant::Primary
        };
        let frame = Frame::new(Size::Small, role);
        let error = gtk::Label::builder()
            .css_classes(["error"])
            .wrap(true)
            .xalign(0.0)
            .accessible_role(gtk::AccessibleRole::Alert)
            .visible(false)
            .build();
        let about = question.about.as_ref().map(|about| {
            let excerpt = Excerpt::new(&frame.body);
            if about.can_skip {
                frame.body.append(&tip());
            }
            excerpt
        });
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
            careful: question.danger && question.about.is_none(),
            about,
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
        if let (Some(excerpt), Some(about)) = (&self.about, &question.about) {
            excerpt.draw(about);
        }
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

    /// Where the focus goes after a message is deleted.
    fn after_deleting(&self) -> Option<Box<dyn FnOnce()>> {
        let Modal::Message {
            message,
            dialog: MessageDialog::Delete(_),
            ..
        } = &self.modal
        else {
            return None;
        };
        let rows = self.context.chat.rows()?;
        Some(rows.after_deleting(message))
    }

    fn go(self: &Rc<Self>) {
        self.busy.set(true);
        self.fail("");
        self.refresh();
        let this = Rc::clone(self);
        let settle = self.after_deleting();
        let work = async move {
            let answered = answer(Rc::clone(&this.context.app), this.modal.clone()).await;
            this.busy.set(false);
            // Not a dialog that has taken its place.
            let is_open = this.context.app.stores.ui.get().modal() == Some(&this.modal);
            match answered {
                Ok(()) if is_open => {
                    dismiss(&this.context);
                    if let Some(settle) = settle {
                        settle();
                    }
                }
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

    fn first(&self) -> gtk::Widget {
        let first = if self.careful {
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
