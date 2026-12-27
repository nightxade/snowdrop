//! Adds people to a group.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::backend::GroupChange;
use snowdrop_domain::ConversationId;
use snowdrop_domain::text::strip_bidi_controls;
use snowdrop_view::dialog::group::{Access, Doing, People};

use crate::context::Context;
use crate::controls::{Alert, Variant, button, set_busy};
use crate::dialogs::people::Picker;
use crate::modal::{Dialog, Frame, Size, dismiss};

pub struct AddMembers {
    context: Context,
    chat: ConversationId,
    frame: Frame,
    people: Rc<Picker>,
    error: Alert,
    cancel: gtk::Button,
    add: gtk::Button,
    doing: Doing,
    watching: Cell<Option<Subscription>>,
}

impl AddMembers {
    pub fn new(context: &Context, chat: &ConversationId) -> Option<Rc<Self>> {
        Access::of(&context.app, chat)?;
        let this = Rc::new_cyclic(|this: &Weak<Self>| {
            let frame = Frame::new(Size::Large, gtk::AccessibleRole::Dialog);
            let with = this.clone();
            let people = Picker::new(context, People::joining(chat), move || {
                if let Some(this) = with.upgrade() {
                    this.doing.say(None);
                    this.draw();
                }
            });
            let error = Alert::new();
            frame.body.append(&people.root);
            frame.body.append(&error.0);
            let cancel = button("Cancel", Variant::Ghost);
            let add = button("Add members", Variant::Primary);
            frame.end_with(&[&cancel, &add]);
            Self {
                context: context.clone(),
                chat: chat.clone(),
                frame,
                people,
                error,
                cancel,
                add,
                doing: Doing::default(),
                watching: Cell::default(),
            }
        });
        let with = Rc::downgrade(&this);
        let changed = this.doing.changed().subscribe(move |()| {
            if let Some(this) = with.upgrade() {
                this.draw();
            }
        });
        this.watching.set(Some(changed));
        let with = Rc::downgrade(&this);
        this.cancel.connect_clicked(move |_| {
            if let Some(this) = with.upgrade().filter(|this| !this.doing.is_busy()) {
                dismiss(&this.context);
            }
        });
        let with = Rc::downgrade(&this);
        this.add.connect_clicked(move |_| {
            if let Some(this) = with.upgrade() {
                this.go();
            }
        });
        this.draw();
        Some(this)
    }

    /// False if the group is gone.
    fn draw(&self) -> bool {
        let Some(access) = Access::of(&self.context.app, &self.chat) else {
            return false;
        };
        let group = strip_bidi_controls(&access.group.title);
        let about = format!("Choose who to add to “{group}”.");
        self.frame.say("Add members", Some(&about));
        let (count, busy) = (self.people.count(), self.doing.is_busy());
        self.add.set_label(&match count {
            _ if busy => "Adding…".to_owned(),
            0 => "Add members".to_owned(),
            1 => "Add 1 member".to_owned(),
            _ => format!("Add {count} members"),
        });
        self.add.set_sensitive(count > 0 && access.can_add);
        for button in [&self.cancel, &self.add] {
            set_busy(button, busy);
        }
        self.people.set_busy(busy);
        self.error.say(self.doing.failure().as_deref());
        true
    }

    fn go(&self) {
        let app = &self.context.app;
        let change = GroupChange {
            add_members: self.people.picked(),
            ..GroupChange::default()
        };
        let context = self.context.clone();
        let work = || app.groups.update(&self.chat, change);
        self.doing.run(app, work, move |()| dismiss(&context));
    }
}

impl Dialog for AddMembers {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.people.text.clone().upcast()
    }

    fn refresh(&self) -> bool {
        // They join as they are added: until that is through they stay picked.
        if !self.doing.is_busy() {
            self.people.refresh();
        }
        self.draw()
    }

    fn is_busy(&self) -> bool {
        self.doing.is_busy()
    }
}
