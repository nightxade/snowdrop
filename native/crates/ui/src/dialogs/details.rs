//! When a message was sent, whom it reached, and its files.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::prelude::*;
use snowdrop_core::Timer;
use snowdrop_domain::{ConversationId, MessageId};
use snowdrop_view::dialog::{Details, Person};

use snowdrop_view::Portraits;

use crate::avatar::Avatar;
use crate::context::Context;
use crate::modal::{Dialog, Frame, Size};
use crate::parts::line;

/// How often it looks again how long the message still has.
const TICK: Duration = Duration::from_secs(60);

pub struct MessageDetails {
    context: Context,
    chat: ConversationId,
    message: MessageId,
    frame: Frame,
    shown: RefCell<Option<Details>>,
    tick: RefCell<Option<Timer>>,
}

impl MessageDetails {
    pub fn new(context: &Context, chat: &ConversationId, message: &MessageId) -> Option<Rc<Self>> {
        let frame = Frame::new(Size::Small, gtk::AccessibleRole::Dialog);
        frame.say("Message details", None);
        frame.root.set_focusable(true);
        let this = Rc::new(Self {
            context: context.clone(),
            chat: chat.clone(),
            message: message.clone(),
            frame,
            shown: RefCell::default(),
            tick: RefCell::default(),
        });
        this.tick_on();
        this.refresh().then_some(this)
    }

    fn tick_on(self: &Rc<Self>) {
        let this: Weak<Self> = Rc::downgrade(self);
        let runtime = &self.context.app.app().runtime;
        let next = runtime.after(TICK, move || {
            if let Some(this) = this.upgrade() {
                // Once the message is gone, the store says so.
                this.refresh();
                this.tick_on();
            }
        });
        self.tick.replace(Some(next));
    }

    fn draw(&self, details: &Details) {
        let body = &self.frame.body;
        let portraits = &self.context.portraits;
        while let Some(part) = body.first_child() {
            body.remove(&part);
        }
        let facts = column("facts");
        for (what, when) in &details.times {
            let fact = column("fact");
            fact.append(&says("fact-label", what));
            fact.append(&says("fact-value", when));
            facts.append(&fact);
        }
        body.append(&facts);
        for (title, people) in &details.people {
            body.append(&group(
                title,
                people.iter().map(|who| person(portraits, who)),
            ));
        }
        if !details.files.is_empty() {
            let files = details.files.iter();
            let files = files.map(|(name, kind)| file(name.as_deref(), kind));
            body.append(&group("Files", files));
        }
    }
}

impl Dialog for MessageDetails {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    /// There is nothing to do in it but read.
    fn first(&self) -> gtk::Widget {
        self.frame.root.clone().upcast()
    }

    fn refresh(&self) -> bool {
        let context = &self.context;
        let now = Details::of(&context.app, &context.dates, &self.chat, &self.message);
        if let Some(details) = &now
            && *self.shown.borrow() != now
        {
            self.draw(details);
            self.shown.replace(now.clone());
        }
        now.is_some()
    }
}

pub(super) fn column(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

pub(super) fn says(class: &str, text: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .build()
}

/// A title, and a list below it.
fn group(title: &str, rows: impl Iterator<Item = gtk::Box>) -> gtk::Box {
    let heading = says("group-title", title);
    heading.set_accessible_role(gtk::AccessibleRole::Heading);
    let list = column("people");
    list.set_accessible_role(gtk::AccessibleRole::List);
    for row in rows {
        row.set_accessible_role(gtk::AccessibleRole::ListItem);
        list.append(&row);
    }
    let group = column("detail-group");
    group.append(&heading);
    group.append(&list);
    group
}

pub(super) fn person(portraits: &Portraits, person: &Person) -> gtk::Box {
    let name = line("person-name");
    name.set_text(&person.name);
    name.set_tooltip_text(Some(&person.name));
    let who = column("who");
    who.set_valign(gtk::Align::Center);
    who.append(&name);
    if !person.when.is_empty() {
        who.append(&says("detail", &person.when));
    }
    let row = gtk::Box::builder().css_classes(["person"]).build();
    if let Some(face) = &person.face {
        let avatar = Avatar::new(portraits, 32);
        avatar.draw(face);
        row.append(&avatar.root);
    }
    row.append(&who);
    row
}

fn file(name: Option<&str>, kind: &str) -> gtk::Box {
    let row = column("file-detail");
    if let Some(text) = name {
        let name = line("person-name");
        name.set_text(text);
        name.set_tooltip_text(Some(text));
        row.append(&name);
    }
    row.append(&says("detail", kind));
    row
}
