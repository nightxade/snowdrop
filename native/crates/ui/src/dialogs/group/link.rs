//! The link others join a group with: on or off, copied, shown as a QR code, or replaced.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::GroupLinkMode;
use snowdrop_view::dialog::group::GroupLink;
use snowdrop_view::menu::Choice;

use crate::context::Context;
use crate::controls::{Alert, Switch, Variant, button, heading, set_busy};
use crate::icon::{Icon, Shape};
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::parts::{name, row};
use crate::qr;
use crate::wrap::wrapping;

/// How wide and high the QR code is, in px.
const CODE: f64 = 168.0;
const MODES: [(GroupLinkMode, &str); 2] = [
    (GroupLinkMode::On, "They join right away"),
    (GroupLinkMode::Approval, "An admin approves them"),
];

pub struct GroupLinkDialog {
    context: Context,
    link: GroupLink,
    frame: Frame,
    shows: gtk::Box,
    switch: Switch,
    /// What there is while it is on.
    card: gtk::Box,
    text: gtk::Label,
    code: gtk::Box,
    drawn: RefCell<Option<String>>,
    modes: Vec<gtk::Button>,
    unknown: gtk::Label,
    reset: gtk::Button,
    status: gtk::Label,
    error: Alert,
    done: gtk::Button,
    cancel: gtk::Button,
    confirm: gtk::Button,
    /// It asks whether to replace the link.
    asks: Cell<bool>,
    watching: Cell<Option<Subscription>>,
}

fn small(label: &str, icon: Option<Shape>) -> gtk::Button {
    let made = button(label, Variant::Secondary);
    made.add_css_class("small");
    if let Some(icon) = icon {
        let icon = Icon::new(icon, 14);
        let label = gtk::Label::new(Some(label));
        made.set_child(Some(&row(&[icon.upcast_ref(), label.upcast_ref()])));
    }
    name(&made, label);
    made
}

fn hint() -> gtk::Label {
    gtk::Label::builder()
        .css_classes(["hint"])
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(1)
        .hexpand(true)
        .build()
}

fn column(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

impl GroupLinkDialog {
    pub fn new(context: &Context, chat: &ConversationId) -> Option<Rc<Self>> {
        let link = GroupLink::new(&context.app, chat);
        link.shown()?;
        let this = Rc::new(Self::build(context, link));
        this.listen();
        this.draw();
        Some(this)
    }

    fn build(context: &Context, link: GroupLink) -> Self {
        let frame = Frame::new(Size::Medium, gtk::AccessibleRole::Dialog);
        let shows = column("group-link");
        let switch = Switch::new("Group link", false);
        shows.append(&switch.root);
        let card = column("group-link");
        let text = gtk::Label::builder()
            .css_classes(["link-text"])
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::Char)
            .max_width_chars(1)
            .hexpand(true)
            .build();
        let copy = small("Copy link", Some(Shape::Copy));
        copy.set_valign(gtk::Align::Center);
        let with = context.clone();
        let of = text.downgrade();
        copy.connect_clicked(move |_| {
            if let Some(text) = of.upgrade() {
                with.choose(&Choice::Copy {
                    text: text.text().into(),
                    what: "group link",
                });
            }
        });
        let written = gtk::Box::builder().css_classes(["link-card"]).build();
        written.append(&text);
        written.append(&copy);
        card.append(&written);
        let code = gtk::Box::builder().halign(gtk::Align::Center).build();
        card.append(&code);
        let choice = column("labelled");
        choice.set_accessible_role(gtk::AccessibleRole::Group);
        name(&choice, "When someone opens the link");
        choice.append(&heading("When someone opens the link"));
        let both = wrapping("link-modes");
        let modes = MODES.map(|(_, label)| small(label, None)).to_vec();
        for mode in &modes {
            both.append(mode);
        }
        choice.append(&both);
        let unknown = hint();
        unknown.set_text(
            "Signal doesn’t tell Snowdrop which of these is set now. Pick one to change it.",
        );
        choice.append(&unknown);
        card.append(&choice);
        let reset = small("Reset link", Some(Shape::RefreshCw));
        reset.set_halign(gtk::Align::Start);
        card.append(&reset);
        shows.append(&card);
        let status = hint();
        status.set_accessible_role(gtk::AccessibleRole::Status);
        shows.append(&status);
        frame.body.append(&shows);
        let error = Alert::new();
        frame.body.append(&error.0);

        let done = button("Done", Variant::Primary);
        let cancel = button("Cancel", Variant::Ghost);
        let confirm = button("Reset link", Variant::Danger);
        frame.end_with(&[&done, &cancel, &confirm]);
        cancel.set_hexpand(true);
        cancel.set_halign(gtk::Align::End);
        Self {
            context: context.clone(),
            link,
            frame,
            shows,
            switch,
            card,
            text,
            code,
            drawn: RefCell::default(),
            modes,
            unknown,
            reset,
            status,
            error,
            done,
            cancel,
            confirm,
            asks: Cell::default(),
            watching: Cell::default(),
        }
    }

    fn listen(self: &Rc<Self>) {
        let with = Rc::downgrade(self);
        let changed = self.link.doing.changed().subscribe(move |()| {
            if let Some(this) = with.upgrade() {
                this.draw();
            }
        });
        self.watching.set(Some(changed));
        let with = Rc::downgrade(self);
        self.switch.on_change(move |on| {
            if let Some(this) = with.upgrade() {
                this.link.turn(on);
                this.draw();
            }
        });
        for (button, (mode, _)) in self.modes.iter().zip(MODES) {
            let with = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(this) = with.upgrade() {
                    this.link.set(mode);
                }
            });
        }
        let pressed = |button: &gtk::Button, then: fn(&Rc<Self>)| {
            let with: Weak<Self> = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(this) = with.upgrade() {
                    then(&this);
                }
            });
        };
        pressed(&self.done, |this| dismiss(&this.context));
        pressed(&self.reset, |this| {
            if !this.link.doing.is_busy() {
                this.ask(true);
            }
        });
        pressed(&self.cancel, |this| {
            if !this.link.doing.is_busy() {
                this.ask(false);
            }
        });
        pressed(&self.confirm, |this| {
            let with = Rc::downgrade(this);
            this.link.reset(move || {
                if let Some(this) = with.upgrade() {
                    this.ask(false);
                }
            });
        });
    }

    fn ask(&self, asks: bool) {
        self.asks.set(asks);
        self.link.doing.say(None);
        self.draw();
        // The button that was pressed is gone.
        if asks {
            self.cancel.grab_focus();
        } else if !self.reset.grab_focus() {
            self.done.grab_focus();
        }
    }

    /// False if the group is gone.
    fn draw(&self) -> bool {
        let Some(shown) = self.link.shown() else {
            return false;
        };
        let (asks, busy) = (self.asks.get(), self.link.doing.is_busy());
        if asks {
            let about = "People will no longer be able to join the group using the current link.";
            self.frame.say("Reset the group link?", Some(about));
        } else {
            let about = "Anyone with the link can ask to join, or join straight away, depending on \
                         the setting below.";
            self.frame.say("Group link", Some(about));
        }
        self.shows.set_visible(!asks);
        self.done.set_visible(!asks);
        self.cancel.set_visible(asks);
        self.confirm.set_visible(asks);
        self.confirm
            .set_label(if busy { "Resetting…" } else { "Reset link" });
        for button in [&self.cancel, &self.confirm] {
            set_busy(button, busy);
        }
        // For good: while something is saved they keep the focus.
        let is_reader = shown.is_locked && !busy;
        self.switch.set(shown.link.is_some());
        self.switch
            .describe(if shown.link.is_some() { "On" } else { "Off" });
        self.switch.root.set_sensitive(!is_reader);
        set_busy(&self.switch.root, busy);
        self.reset.set_sensitive(!is_reader);
        set_busy(&self.reset, busy);
        for (button, (mode, _)) in self.modes.iter().zip(MODES) {
            let is_on = shown.mode == Some(mode);
            let class = if is_on { "primary" } else { "secondary" };
            button.set_css_classes(&["button", class, "small"]);
            button.update_state(&[gtk::accessible::State::Pressed(if is_on {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            })]);
            button.set_sensitive(!is_reader);
            set_busy(button, busy);
        }
        self.unknown.set_visible(shown.mode.is_none());
        self.card.set_visible(shown.link.is_some());
        self.draw_link(shown.link);
        let saves = busy && !asks;
        self.status.set_text(if saves { "Saving…" } else { "" });
        self.status.set_visible(saves);
        self.error.say(self.link.doing.failure().as_deref());
        true
    }

    fn draw_link(&self, link: Option<String>) {
        if *self.drawn.borrow() == link {
            return;
        }
        while let Some(old) = self.code.first_child() {
            self.code.remove(&old);
        }
        if let Some(link) = &link {
            self.text.set_text(link);
            #[allow(clippy::cast_possible_truncation, reason = "a size on a screen")]
            let side = (CODE * self.context.scale()).round() as i32;
            let code = qr::code(qr::Said::Text(link), side, "QR code for the group link");
            if let Some(code) = code {
                self.code.append(&code);
            }
        }
        self.drawn.replace(link);
    }
}

impl Dialog for GroupLinkDialog {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        if self.switch.root.is_sensitive() {
            self.switch.root.clone().upcast()
        } else {
            self.done.clone().upcast()
        }
    }

    fn refresh(&self) -> bool {
        self.draw()
    }

    fn is_busy(&self) -> bool {
        self.asks.get() && self.link.doing.is_busy()
    }

    fn turn_back(&self) -> bool {
        let asks = self.asks.get();
        if asks {
            self.ask(false);
        }
        asks
    }
}
