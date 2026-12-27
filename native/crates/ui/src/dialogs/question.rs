//! Asks, then does what it asked about: the dialog stays until that went through, and says so if
//! it did not.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_core::stores::ui::{GroupDialog, MemberAction, MessageDialog, Modal};
use snowdrop_view::dialog::group::People;
use snowdrop_view::dialog::{About, Question, answer};

use crate::context::Context;
use crate::controls::{Alert, Variant, button, set_busy};
use crate::dialogs::people::Picker;
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::parts::key_caps;

pub struct Asking {
    context: Context,
    modal: Modal,
    frame: Frame,
    cancel: gtk::Button,
    confirm: gtk::Button,
    error: Alert,
    /// Who takes the user's place, if someone has to.
    successors: Option<Rc<Picker>>,
    /// As it was before it was answered: what is done can take away what it was about.
    question: RefCell<Question>,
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
        let error = Alert::new();
        let about = question.about.as_ref().map(|about| {
            let excerpt = Excerpt::new(&frame.body);
            if about.can_skip {
                frame.body.append(&tip());
            }
            excerpt
        });
        let cancel = button("Cancel", Variant::Ghost);
        let confirm = button(question.confirm, variant);
        frame.end_with(&[&cancel, &confirm]);
        let this = Rc::new_cyclic(|this: &Weak<Self>| {
            let successors = Self::successors(context, &modal, this);
            if let Some(successors) = &successors {
                frame.body.append(&successors.root);
            }
            frame.body.append(&error.0);
            Self {
                context: context.clone(),
                modal,
                frame,
                cancel,
                confirm,
                error,
                successors,
                careful: question.careful,
                question: RefCell::new(question),
                about,
                busy: Cell::new(false),
            }
        });
        this.draw();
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

    fn successors(context: &Context, modal: &Modal, this: &Weak<Self>) -> Option<Rc<Picker>> {
        let Modal::Group {
            chat,
            dialog: GroupDialog::Leave,
        } = modal
        else {
            return None;
        };
        let with = this.clone();
        Some(Picker::new(context, People::successors(chat), move || {
            if let Some(this) = with.upgrade() {
                this.draw();
            }
        }))
    }

    fn draw(&self) {
        let question = &*self.question.borrow();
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
        let mut is_ready = !question.refused;
        if let Some(successors) = &self.successors {
            successors.root.set_visible(question.needs_admin);
            successors.set_busy(busy);
            is_ready &= !question.needs_admin || successors.count() > 0;
        }
        self.confirm.set_sensitive(is_ready);
        for button in [&self.cancel, &self.confirm] {
            set_busy(button, busy);
        }
    }

    /// Where the focus goes when what opened this goes with the answer.
    fn settling(&self) -> Option<Box<dyn FnOnce()>> {
        if let Modal::Group {
            dialog: GroupDialog::Member { member, action },
            ..
        } = &self.modal
        {
            let answers = matches!(
                action,
                MemberAction::Approve | MemberAction::Deny | MemberAction::Revoke
            );
            return answers
                .then(|| self.context.members.after_answering(member))
                .flatten();
        }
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
        self.error.say(None);
        self.draw();
        let this = Rc::clone(self);
        let settle = self.settling();
        let app = Rc::clone(&self.context.app);
        let question = self.question.borrow().clone();
        let picker = self.successors.as_ref().filter(|_| question.needs_admin);
        let admins = picker.map(|picker| picker.picked()).unwrap_or_default();
        let work = async move {
            let answered = answer(app, this.modal.clone(), admins).await;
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
                    this.error.say(Some(&why));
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
        if self.busy.get() {
            return true;
        }
        if let Some(successors) = &self.successors {
            successors.refresh();
        }
        let question = Question::of(&self.context.app, &self.modal);
        let is_there = question.is_some();
        if let Some(question) = question {
            self.question.replace(question);
            self.draw();
        }
        is_there
    }

    fn is_busy(&self) -> bool {
        self.busy.get()
    }
}
