//! The rows of a chat: its messages, and what is between them.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_app::actions::Action;
use snowdrop_core::stores::ui::Modal;
use snowdrop_domain::MessageId;
use snowdrop_view::{OpenChat, Shows, SystemButton, SystemIcon, SystemRow};

use super::Here;
use super::message::Message;
use super::start::Top;
use super::text::Stretch;
use crate::boxed;
use crate::icon::{Icon, Shape};
use crate::parts::flowing;
use crate::prose::Prose;
use crate::style::Mark;

pub enum Row {
    Top(Top),
    Day(gtk::Box, gtk::Label),
    New(gtk::Box),
    System(System),
    Message(Box<Message>),
}

impl Row {
    pub fn new(here: &Here, chat: &OpenChat, shows: &Shows) -> Self {
        let row = match shows {
            Shows::Day(_) => {
                let day = gtk::Label::builder().css_classes(["day-label"]).build();
                let root = gtk::Box::builder().css_classes(["day"]).build();
                root.hook("day-divider");
                root.append(&rule());
                root.append(&day);
                root.append(&rule());
                Self::Day(root, day)
            }
            Shows::New => {
                let tag = gtk::Label::builder()
                    .css_classes(["new-tag"])
                    .label("New")
                    .build();
                crate::parts::name(&tag, "New messages below");
                let root = gtk::Box::builder().css_classes(["new"]).build();
                root.hook("new-divider");
                let before = rule();
                boxed::only(&before);
                root.append(&before);
                root.append(&tag);
                root.append(&rule());
                Self::New(root)
            }
            Shows::System(_) => Self::System(System::new(here)),
            Shows::Message { .. } => Self::Message(Box::new(Message::new(here))),
        };
        row.draw(chat, shows);
        row
    }

    pub fn root(&self) -> gtk::Widget {
        match self {
            Self::Top(top) => top.root.clone().upcast(),
            Self::Day(root, _) | Self::New(root) => root.clone().upcast(),
            Self::System(row) => row.root.clone().upcast(),
            Self::Message(row) => row.root.clone().upcast(),
        }
    }

    /// Shows what the line says now. A line never turns into another kind.
    pub fn draw(&self, chat: &OpenChat, shows: &Shows) {
        match (self, shows) {
            (Self::Day(_, label), Shows::Day(day)) => label.set_text(day),
            (Self::System(row), Shows::System(id)) => row.draw(chat, id),
            (Self::Message(row), Shows::Message { id, opens }) => {
                if let Some(message) = chat.message(id, *opens) {
                    row.draw(message);
                }
            }
            _ => {}
        }
    }

    /// What can be done with it may have changed.
    pub fn refresh(&self) {
        if let Self::Message(row) = self {
            row.at_hand.refresh();
        }
    }

    /// Tab comes to this message.
    pub fn set_current(&self, current: bool) {
        if let Self::Message(row) = self {
            row.set_current(current);
        }
    }

    pub fn grab_focus(&self) {
        if let Self::Message(row) = self {
            row.grab_focus();
        }
    }

    pub fn pick_reaction(&self) {
        if let Self::Message(row) = self {
            row.at_hand.pick_reaction();
        }
    }

    pub fn selected(&self) -> Option<String> {
        match self {
            Self::Message(row) => row.text.selected(),
            _ => None,
        }
    }

    pub fn deselect(&self) {
        if let Self::Message(row) = self {
            row.text.deselect();
        }
    }

    /// What of it is in a selection of more than one text. A line about the chat is so as a whole.
    pub fn choose(&self, chosen: Option<Stretch>) {
        match self {
            Self::Message(row) => row.text.choose(chosen),
            Self::System(row) => row.text.mark("chosen", chosen.is_some()),
            _ => {}
        }
    }

    /// What can be selected in it, from the top down.
    pub fn texts(&self) -> Vec<Selectable> {
        match self {
            Self::Message(row) => {
                let parts = row.text.parts().into_iter();
                parts.map(Selectable::Part).collect()
            }
            Self::System(row) => vec![Selectable::Whole(row.text.clone())],
            _ => Vec::new(),
        }
    }
}

pub enum Selectable {
    Part(Prose),
    /// All or nothing of it.
    Whole(gtk::Label),
}

impl Selectable {
    pub fn widget(&self) -> &gtk::Widget {
        match self {
            Self::Part(prose) => prose.upcast_ref(),
            Self::Whole(label) => label.upcast_ref(),
        }
    }
}

/// The column before the text. What is in it can go to its end, and does not make it any wider.
pub fn gutter(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .css_classes([class])
        .hexpand(false)
        .build()
}

fn rule() -> gtk::Box {
    gtk::Box::builder()
        .css_classes(["rule"])
        .hexpand(true)
        .valign(gtk::Align::Center)
        .build()
}

/// Something that happened in the chat.
pub struct System {
    root: gtk::Box,
    icon: Icon,
    text: gtk::Label,
    button: gtk::Button,
    clock: gtk::Label,
    shown: Rc<RefCell<Option<SystemRow>>>,
}

impl System {
    fn new(here: &Here) -> Self {
        let icon = Icon::new(Shape::Info, 16);
        icon.set_hexpand(true);
        boxed::never(&icon);
        let gutter = gutter("system-gutter");
        gutter.append(&icon);
        let text = flowing().css_classes(["system-text"]).xalign(0.0).build();
        let button = gtk::Button::builder()
            .css_classes(["system-action"])
            .valign(gtk::Align::Center)
            .build();
        let shown: Rc<RefCell<Option<SystemRow>>> = Rc::default();
        let (here, says) = (here.clone(), Rc::clone(&shown));
        button.connect_clicked(move |_| {
            let button = says.borrow().as_ref().and_then(|row| row.button.clone());
            match button {
                Some(SystemButton::SafetyNumber(contact)) => {
                    let dialog = Modal::SafetyNumber(contact);
                    here.context.app.act(Action::Open(dialog));
                }
                Some(SystemButton::Message { id, gone: false }) => here.rows.reveal(&id),
                Some(SystemButton::Message { gone: true, .. }) | None => {}
            }
        });
        let clock = gtk::Label::builder().css_classes(["system-time"]).build();
        let gap = gtk::Box::builder().hexpand(true).build();
        let root = gtk::Box::builder().css_classes(["system"]).build();
        root.hook("system-message");
        root.append(&gutter);
        root.append(&text);
        root.append(&button);
        root.append(&gap);
        root.append(&clock);
        Self {
            root,
            icon,
            text,
            button,
            clock,
            shown,
        }
    }

    fn draw(&self, chat: &OpenChat, id: &MessageId) {
        let Some(now) = chat.system(id) else { return };
        if self.shown.borrow().as_ref() == Some(&now) {
            return;
        }
        self.icon.set_shape(match now.icon {
            SystemIcon::Safety => Shape::ShieldAlert,
            SystemIcon::Pin => Shape::Pin,
            SystemIcon::Timer => Shape::Timer,
            SystemIcon::Joined => Shape::UserPlus,
            SystemIcon::Left => Shape::UserMinus,
            SystemIcon::Changed => Shape::PenLine,
            SystemIcon::Other => Shape::Info,
        });
        self.text.set_text(&now.text);
        self.clock.set_text(&now.clock);
        self.button.set_visible(now.button.is_some());
        if let Some(button) = &now.button {
            let (label, gone) = match button {
                SystemButton::SafetyNumber(_) => ("View Safety Number", false),
                SystemButton::Message { gone: false, .. } => ("Go to message", false),
                SystemButton::Message { gone: true, .. } => ("Message no longer available", true),
            };
            self.button.set_label(label);
            self.button.mark("disabled", gone);
        }
        self.shown.replace(Some(now));
    }
}
