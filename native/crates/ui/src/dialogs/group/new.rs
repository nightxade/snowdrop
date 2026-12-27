//! Makes a group, in two steps: who is in it, then its name and photo.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::backend::NewGroup as Wanted;
use snowdrop_core::stores::ui::Place;
use snowdrop_domain::ConversationId;
use snowdrop_domain::groups::normalize_group_title;
use snowdrop_view::dialog::group::{Doing, GroupForm, People};

use super::form::NameLine;
use crate::context::Context;
use crate::controls::{Alert, Variant, button, on_enter, set_busy};
use crate::dialogs::people::Picker;
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::navigation;
use crate::photo::Photo;

pub struct NewGroup {
    context: Context,
    frame: Frame,
    people: Rc<Picker>,
    details: gtk::Box,
    photo: Rc<Photo>,
    name: NameLine,
    error: Alert,
    /// Cancel, then Back.
    back: gtk::Button,
    /// Next, then Create group.
    next: gtk::Button,
    names: Cell<bool>,
    form: RefCell<GroupForm>,
    doing: Doing,
    watching: Cell<Option<Subscription>>,
}

impl NewGroup {
    pub fn new(context: &Context) -> Rc<Self> {
        let this = Rc::new_cyclic(|this: &std::rc::Weak<Self>| {
            let frame = Frame::new(Size::Large, gtk::AccessibleRole::Dialog);
            let with = this.clone();
            let people = Picker::new(context, People::contacts(), move || {
                if let Some(this) = with.upgrade() {
                    this.draw();
                }
            });
            frame.body.append(&people.root);
            let details = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes(["group-form"])
                .visible(false)
                .build();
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
            });
            let name = NameLine::new("Group name (required)");
            let error = Alert::new();
            details.append(&photo.root);
            details.append(&name.line.root);
            details.append(&error.0);
            frame.body.append(&details);
            let back = button("Cancel", Variant::Ghost);
            let next = button("Next", Variant::Primary);
            frame.end_with(&[&back, &next]);
            Self {
                context: context.clone(),
                frame,
                people,
                details,
                photo,
                name,
                error,
                back,
                next,
                names: Cell::default(),
                form: RefCell::default(),
                doing: Doing::default(),
                watching: Cell::default(),
            }
        });
        this.listen();
        this.draw();
        this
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
        on_enter(&self.details, move || {
            if let Some(this) = with.upgrade() {
                this.create();
            }
        });
        let with = Rc::downgrade(self);
        self.back.connect_clicked(move |_| {
            if let Some(this) = with.upgrade().filter(|this| !this.doing.is_busy()) {
                if this.names.get() {
                    this.go_to(false);
                } else {
                    dismiss(&this.context);
                }
            }
        });
        let with = Rc::downgrade(self);
        self.next.connect_clicked(move |_| match with.upgrade() {
            Some(this) if this.names.get() => this.create(),
            Some(this) => this.go_to(true),
            None => {}
        });
    }

    fn go_to(&self, names: bool) {
        self.names.set(names);
        self.doing.say(None);
        self.people.root.set_visible(!names);
        self.details.set_visible(names);
        // The button that was pressed is another one now.
        self.first().grab_focus();
        self.draw();
    }

    fn draw(&self) {
        let (names, busy) = (self.names.get(), self.doing.is_busy());
        let form = self.form.borrow();
        if names {
            let count = self.people.count();
            let s = if count == 1 { "" } else { "s" };
            let about = format!("{count} member{s} and you.");
            self.frame.say("Name this group", Some(&about));
        } else {
            let about = "Choose who to start the group with. You can add more people later.";
            self.frame.say("New group", Some(about));
        }
        self.back.set_label(if names { "Back" } else { "Cancel" });
        self.next.set_label(match (names, busy) {
            (true, true) => "Creating…",
            (true, false) => "Create group",
            _ if self.people.count() == 0 => "Next without members",
            _ => "Next",
        });
        self.next.set_sensitive(!names || form.has_name());
        for button in [&self.back, &self.next] {
            set_busy(button, busy);
        }
        self.photo.draw(form.face(&self.context.app), busy);
        self.name.draw(form.title(), form.title_left(), busy);
        self.error.say(self.doing.failure().as_deref());
    }

    fn create(self: &Rc<Self>) {
        let form = self.form.borrow().clone();
        if !form.has_name() {
            return;
        }
        let group = Wanted {
            title: normalize_group_title(form.title()),
            members: self.people.picked(),
            avatar: form.photo,
        };
        let app = &self.context.app;
        let with = Rc::downgrade(self);
        let work = || app.groups.create(group);
        self.doing.run(app, work, move |chat| {
            if let Some(this) = with.upgrade() {
                this.open(&chat);
            }
        });
    }

    fn open(&self, chat: &ConversationId) {
        let context = &self.context;
        dismiss(context);
        navigation::go_to_chat(context, Place::Home, chat);
        context.go_on_writing();
        context.picked();
    }
}

impl Dialog for NewGroup {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        if self.names.get() {
            self.name.line.text.clone().upcast()
        } else {
            self.people.text.clone().upcast()
        }
    }

    fn refresh(&self) -> bool {
        self.people.refresh();
        true
    }

    fn is_busy(&self) -> bool {
        self.doing.is_busy()
    }
}
