//! Who may do what in a group.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::GroupPermission;
use snowdrop_view::dialog::group::{GroupRules, Rule};

use crate::context::Context;
use crate::controls::{Alert, Variant, button, set_busy};
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::select::Select;

const CHOICES: [(GroupPermission, &str); 2] = [
    (GroupPermission::EveryMember, "All members"),
    (GroupPermission::OnlyAdmins, "Only admins"),
];

pub struct Permissions {
    frame: Frame,
    rules: GroupRules,
    choices: Vec<Select<GroupPermission>>,
    locked: gtk::Label,
    status: gtk::Label,
    error: Alert,
    done: gtk::Button,
    watching: Cell<Option<Subscription>>,
}

fn text(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(1)
        .hexpand(true)
        .build()
}

impl Permissions {
    pub fn new(context: &Context, chat: &ConversationId) -> Option<Rc<Self>> {
        let rules = GroupRules::new(&context.app, chat);
        rules.shown()?;
        let frame = Frame::new(Size::Medium, gtk::AccessibleRole::Dialog);
        frame.say(
            "Permissions",
            Some("Only admins can change who is allowed to do what in this group."),
        );
        let choices: Vec<_> = Rule::ALL
            .iter()
            .map(|rule| Select::new(rule.label(), rule.hint(), &CHOICES))
            .collect();
        for (rule, select) in Rule::ALL.iter().zip(&choices) {
            let (label, hint) = (text("permission-label"), text("hint"));
            label.set_text(rule.label());
            hint.set_text(rule.hint());
            let about = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes(["permission-text"])
                .build();
            about.append(&label);
            about.append(&hint);
            let line = gtk::Box::builder().css_classes(["permission"]).build();
            line.append(&about);
            line.append(&select.root);
            frame.body.append(&line);
        }
        let (locked, status, error) = (text("hint"), text("hint"), Alert::new());
        status.set_accessible_role(gtk::AccessibleRole::Status);
        for below in [&locked, &status, &error.0] {
            frame.body.append(below);
        }
        let done = button("Done", Variant::Primary);
        let with = context.clone();
        done.connect_clicked(move |_| dismiss(&with));
        frame.end_with(&[&done]);
        let this = Rc::new(Self {
            frame,
            rules,
            choices,
            locked,
            status,
            error,
            done,
            watching: Cell::default(),
        });
        for (rule, select) in Rule::ALL.into_iter().zip(&this.choices) {
            let with = Rc::downgrade(&this);
            select.on_change(move |to| {
                if let Some(this) = with.upgrade() {
                    this.rules.change(rule, to);
                }
            });
        }
        let with = Rc::downgrade(&this);
        let changed = this.rules.doing.changed().subscribe(move |()| {
            if let Some(this) = with.upgrade() {
                this.draw();
            }
        });
        this.watching.set(Some(changed));
        this.draw();
        Some(this)
    }

    /// False if the group is gone.
    fn draw(&self) -> bool {
        let Some(shown) = self.rules.shown() else {
            return false;
        };
        for (select, now) in self.choices.iter().zip(shown.now) {
            select.set(now);
            select.root.set_sensitive(shown.locked.is_none());
            set_busy(&select.root, shown.changing.is_some());
        }
        self.locked.set_text(shown.locked.unwrap_or_default());
        self.locked.set_visible(shown.locked.is_some());
        let saves = shown.changing.is_some();
        self.status.set_text(if saves { "Saving…" } else { "" });
        self.status.set_visible(saves);
        self.error.say(self.rules.doing.failure().as_deref());
        true
    }
}

impl Dialog for Permissions {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        let can_change = self.rules.shown().is_some_and(|shown| shown.can_change);
        match self.choices.first().filter(|_| can_change) {
            Some(select) => select.root.clone().upcast(),
            None => self.done.clone().upcast(),
        }
    }

    fn refresh(&self) -> bool {
        self.draw()
    }
}
