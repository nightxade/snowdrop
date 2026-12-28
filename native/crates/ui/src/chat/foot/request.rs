//! What stands in place of the composer in a chat the user has not let in, has blocked, or can't
//! write in.

use std::cell::Cell;
use std::rc::Rc;

use gtk::accessible::{Property, State};
use gtk::glib;
use gtk::prelude::*;
use snowdrop_app::actions::Action;
use snowdrop_core::stores::ui::Modal;
use snowdrop_view::Request;

use crate::avatar::Avatar;
use crate::boxed;
use crate::chat::Here;
use crate::controls::{Variant, button};
use crate::icon::{Icon, Shape};
use crate::layout::hide;
use crate::parts::line;
use crate::style::Mark;

const FAILED: &str = "Couldn't accept this request. Try again.";

fn bar(label: &str, title: &str) -> gtk::Box {
    let bar = gtk::Box::builder()
        .accessible_role(gtk::AccessibleRole::Region)
        .build();
    bar.update_property(&[Property::Label(label)]);
    bar.hook("message-request");
    bar.append(&boxed::title(title));
    bar
}

/// Says why nothing can be written in a group.
pub fn notice(left: bool) -> gtk::Box {
    let (label, title, shape, text) = if left {
        let text = "You are no longer a member of the group.";
        ("Left group", "left", Shape::LogOut, text)
    } else {
        let text = "Only admins can send messages in this group.";
        (
            "Announcement group",
            "announcements",
            Shape::Megaphone,
            text,
        )
    };
    let bar = bar(label, title);
    bar.add_css_class("group-notice");
    bar.append(&Icon::new(shape, 16));
    let text = gtk::Label::builder()
        .label(text)
        .wrap(true)
        .xalign(0.0)
        .hexpand(true)
        .build();
    bar.append(&text);
    bar
}

pub struct RequestBar {
    pub root: gtk::Box,
    avatar: Avatar,
    name: gtk::Label,
    detail: gtk::Label,
    copy: gtk::Label,
    error: gtk::Label,
    buttons: Vec<gtk::Button>,
}

fn wrapped(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .wrap(true)
        .xalign(0.0)
        .build()
}

impl RequestBar {
    pub fn new(here: &Here, request: &Request) -> Self {
        let (label, title) = if request.blocked {
            ("Blocked conversation", "blocked")
        } else {
            ("Message request", "message request")
        };
        let root = bar(label, title);
        root.set_orientation(gtk::Orientation::Vertical);
        root.add_css_class("request-bar");
        let avatar = Avatar::revealing(&here.context.portraits, 32);
        let (name, detail) = (line("request-name"), line("request-detail"));
        let identity = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        identity.append(&name);
        identity.append(&detail);
        let who = gtk::Box::builder().css_classes(["request-who"]).build();
        who.append(&avatar.root);
        who.append(&identity);
        if !request.blocked {
            let warning = gtk::Box::builder()
                .css_classes(["request-warning", "line"])
                .valign(gtk::Align::Center)
                .build();
            warning.append(&Icon::new(Shape::ShieldAlert, 14));
            warning.append(&gtk::Label::new(Some("Review before you accept")));
            hide("below-520", &warning);
            who.append(&warning);
        }
        let copy = wrapped("request-copy");
        let error = wrapped("request-error");
        error.set_accessible_role(gtk::AccessibleRole::Alert);
        error.set_visible(false);
        let actions = gtk::Box::builder()
            .css_classes(["request-actions"])
            .halign(gtk::Align::End)
            .build();
        root.append(&who);
        root.append(&copy);
        root.append(&error);
        root.append(&actions);

        let mut buttons = Vec::new();
        let mut add = |label: &str, variant| {
            let button = button(label, variant);
            if variant == Variant::Ghost {
                button.add_css_class("takes-away");
            }
            actions.append(&button);
            buttons.push(button.clone());
            button
        };
        let asks = |button: &gtk::Button, modal: Modal| {
            let app = Rc::clone(&here.context.app);
            button.connect_clicked(move |button| {
                if !button.has_css_class("data-busy") {
                    app.act(Action::Open(modal.clone()));
                }
            });
        };
        let chat = || here.chat.clone();
        let block = |unblock| Modal::Block {
            chat: chat(),
            unblock,
        };
        if !request.blocked {
            asks(&add("Block", Variant::Ghost), block(false));
        }
        asks(
            &add("Delete", Variant::Ghost),
            Modal::DeleteRequest { chat: chat() },
        );
        if request.blocked {
            asks(&add("Unblock", Variant::Primary), block(true));
        }
        let accept = (!request.blocked).then(|| add("Accept", Variant::Primary));
        let this = Self {
            root,
            avatar,
            name,
            detail,
            copy,
            error,
            buttons,
        };
        if let Some(accept) = accept {
            this.accepts(here, &accept);
        }
        this.draw(request);
        this
    }

    pub fn draw(&self, request: &Request) {
        self.avatar.draw(&request.face);
        self.name.set_text(&request.name);
        self.detail
            .set_text(request.detail.as_deref().unwrap_or_default());
        self.detail.set_visible(request.detail.is_some());
        self.copy.set_text(&request.about);
    }

    /// Once it is accepted the composer takes the place of this.
    fn accepts(&self, here: &Here, accept: &gtk::Button) {
        let (here, error, buttons) = (here.clone(), self.error.clone(), self.buttons.clone());
        let is_busy = Rc::new(Cell::new(false));
        accept.connect_clicked(move |_| {
            if is_busy.replace(true) {
                return;
            }
            error.set_visible(false);
            let buttons = buttons.clone();
            let set_busy = move |busy| {
                for button in &buttons {
                    button.mark("busy", busy);
                    button.update_state(&[State::Busy(busy)]);
                }
            };
            set_busy(true);
            let app = &here.context.app;
            let done = app.requests.accept(&here.chat);
            let (error, is_busy) = (error.clone(), Rc::clone(&is_busy));
            let work = async move {
                let done = done.await;
                is_busy.set(false);
                set_busy(false);
                if !done {
                    error.set_text(FAILED);
                    error.set_visible(true);
                    let priority = gtk::AccessibleAnnouncementPriority::High;
                    error.announce(FAILED, priority);
                }
            };
            app.app().runtime.spawn(work).detach();
        });
    }

    /// The name of the button that has the focus.
    pub fn focused(&self) -> Option<glib::GString> {
        let focused = self.buttons.iter().find(|button| button.has_focus());
        focused.and_then(ButtonExt::label)
    }

    pub fn focus(&self, label: &str) -> bool {
        let same = |button: &&gtk::Button| button.label().as_deref() == Some(label);
        let button = self.buttons.iter().find(same);
        button.is_some_and(WidgetExt::grab_focus)
    }
}
