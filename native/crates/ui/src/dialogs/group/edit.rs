//! Changes the name, the photo and the description of a group, for everyone in it.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::backend::GroupChange;
use snowdrop_domain::ConversationId;
use snowdrop_view::dialog::group::{Access, Doing, GroupForm};

use super::form::NameLine;
use crate::context::Context;
use crate::controls::{Alert, Area, Variant, button, heading, on_enter, set_busy};
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::photo::{Counter, Photo};

pub struct EditGroup {
    context: Context,
    chat: ConversationId,
    frame: Frame,
    photo: Rc<Photo>,
    name: NameLine,
    about: Area,
    about_left: Counter,
    error: Alert,
    cancel: gtk::Button,
    save: gtk::Button,
    form: RefCell<GroupForm>,
    doing: Doing,
    watching: Cell<Option<Subscription>>,
}

impl EditGroup {
    pub fn new(context: &Context, chat: &ConversationId) -> Option<Rc<Self>> {
        let form = GroupForm::edit(&context.app, chat)?;
        let this = Rc::new_cyclic(|this: &Weak<Self>| {
            let frame = Frame::new(Size::Medium, gtk::AccessibleRole::Dialog);
            frame.say(
                "Edit group",
                Some("Changes are visible to everyone in the group."),
            );
            let with = this.clone();
            let photo = Photo::new(context, "Choose a group photo", move |told| {
                let Some(this) = with.upgrade() else { return };
                let failure = match told {
                    Some(Ok(photo)) => {
                        this.form.borrow_mut().photo = Some(photo);
                        None
                    }
                    Some(Err(why)) => Some(why),
                    None => None,
                };
                this.doing.say(failure);
                this.draw();
            });
            let name = NameLine::new("Group name");
            let about = Area::new("Description");
            about.root.add_css_class("group-about");
            let about_left = Counter::new();
            let note = gtk::Label::builder()
                .label("Visible to members of this group and people who have been invited.")
                .css_classes(["hint"])
                .xalign(0.0)
                .wrap(true)
                .max_width_chars(1)
                .hexpand(true)
                .build();
            let labelled = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes(["labelled"])
                .build();
            labelled.append(&heading("Description"));
            labelled.append(&about.root);
            labelled.append(&crate::parts::row(&[
                note.upcast_ref(),
                about_left.0.upcast_ref(),
            ]));
            let error = Alert::new();
            for part in [&photo.root, &name.line.root, &labelled] {
                frame.body.append(part);
            }
            frame.body.append(&error.0);
            let cancel = button("Cancel", Variant::Ghost);
            let save = button("Save", Variant::Primary);
            frame.end_with(&[&cancel, &save]);
            Self {
                context: context.clone(),
                chat: chat.clone(),
                frame,
                photo,
                name,
                about,
                about_left,
                error,
                cancel,
                save,
                form: RefCell::new(form),
                doing: Doing::default(),
                watching: Cell::default(),
            }
        });
        this.about.set_text(this.form.borrow().description());
        this.listen();
        this.draw();
        Some(this)
    }

    fn listen(self: &Rc<Self>) {
        let with = Rc::downgrade(self);
        let changed = self.doing.changed().subscribe(move |()| {
            if let Some(this) = with.upgrade() {
                this.draw();
            }
        });
        self.watching.set(Some(changed));
        let with = Rc::downgrade(self);
        self.name.line.on_change(move |typed| {
            if let Some(this) = with.upgrade() {
                this.form.borrow_mut().set_title(typed);
                this.doing.say(None);
                this.draw();
            }
        });
        let with = Rc::downgrade(self);
        self.about.on_change(move |typed| {
            let Some(this) = with.upgrade() else { return };
            this.form.borrow_mut().set_description(typed);
            this.doing.say(None);
            this.draw();
            if this.form.borrow().description() != typed {
                // Not while the text is still at what was typed.
                let with = Rc::downgrade(&this);
                glib::idle_add_local_once(move || {
                    if let Some(this) = with.upgrade() {
                        this.about.set_text(this.form.borrow().description());
                    }
                });
            }
        });
        let with = Rc::downgrade(self);
        on_enter(&self.name.line.root, move || {
            if let Some(this) = with.upgrade() {
                this.go();
            }
        });
        let with = Rc::downgrade(self);
        self.cancel.connect_clicked(move |_| {
            if let Some(this) = with.upgrade().filter(|this| !this.doing.is_busy()) {
                dismiss(&this.context);
            }
        });
        let with = Rc::downgrade(self);
        self.save.connect_clicked(move |_| {
            if let Some(this) = with.upgrade() {
                this.go();
            }
        });
    }

    /// What would be sent, if anything can be.
    fn change(&self) -> Option<GroupChange> {
        let form = self.form.borrow();
        let can = Access::of(&self.context.app, &self.chat).is_some_and(|a| a.can_edit);
        let change = form.change();
        (can && form.has_name() && change != GroupChange::default()).then_some(change)
    }

    fn draw(&self) {
        let busy = self.doing.is_busy();
        let form = self.form.borrow();
        self.photo.draw(form.face(&self.context.app), busy);
        self.name.draw(form.title(), form.title_left(), busy);
        self.about.set_busy(busy);
        self.about_left.draw(form.description_left());
        self.save.set_label(if busy { "Saving…" } else { "Save" });
        self.save.set_sensitive(busy || self.change().is_some());
        for button in [&self.cancel, &self.save] {
            set_busy(button, busy);
        }
        self.error.say(self.doing.failure().as_deref());
    }

    fn go(&self) {
        let Some(change) = self.change() else { return };
        let app = &self.context.app;
        let context = self.context.clone();
        let work = || app.groups.update(&self.chat, change);
        self.doing.run(app, work, move |()| dismiss(&context));
    }
}

impl Dialog for EditGroup {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.name.line.text.clone().upcast()
    }

    fn refresh(&self) -> bool {
        self.draw();
        Access::of(&self.context.app, &self.chat).is_some()
    }

    fn is_busy(&self) -> bool {
        self.doing.is_busy()
    }
}
