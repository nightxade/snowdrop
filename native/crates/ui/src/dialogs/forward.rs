//! Forwards messages: picks chats, and lets a message that can change be looked over first.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::Subscription;
use snowdrop_domain::{ConversationId, MessageId};
use snowdrop_view::forward::{ForwardView, Forwarding, Listed, Step};

use super::forwarded::Messages;
use crate::context::Context;
use crate::controls::{Variant, button, heading};
use crate::icon::{Icon, Shape};
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::palette::{About, Item, Line, Nothing, Palette, Picture};
use crate::parts::{key_caps, name};
use crate::style::Mark;

/// How high the text to change can get, as a part of the window.
const PART: f64 = 0.4;

pub struct Forward(Rc<Inner>);

struct Inner {
    context: Context,
    frame: Frame,
    forwarding: Forwarding,
    pick: gtk::Box,
    palette: Palette,
    edit: gtk::ScrolledWindow,
    text: gtk::TextView,
    field: gtk::ScrolledWindow,
    /// What is forwarded, above the list and below the text.
    above: Messages,
    below: Messages,
    notice: gtk::Label,
    /// In each of the steps.
    failures: [gtk::Label; 2],
    footer: Footer,
    /// The step on screen.
    step: Cell<Option<Step>>,
    due: Cell<bool>,
    /// The text on screen is being made what it is: nobody types.
    showing: Cell<bool>,
    /// The user searched for something else.
    afresh: Cell<bool>,
    watching: RefCell<Option<Subscription>>,
}

/// Who gets it, and the buttons.
struct Footer {
    names: gtk::Label,
    hint: gtk::Label,
    keys: gtk::Box,
    keys_do: gtk::Label,
    cancel: gtk::Button,
    back: gtk::Button,
    main: gtk::Button,
    main_icon: Icon,
    main_text: gtk::Label,
}

fn column(classes: &[&str]) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(classes)
        .build()
}

fn said(class: &str, role: gtk::AccessibleRole) -> gtk::Label {
    gtk::Label::builder()
        .css_classes(["forward-notice", class])
        .accessible_role(role)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .visible(false)
        .build()
}

fn say(label: &gtk::Label, text: Option<&str>) {
    label.set_text(text.unwrap_or_default());
    label.set_visible(text.is_some());
}

impl Footer {
    fn new(frame: &Frame) -> Self {
        let one_line = |class: &str| {
            gtk::Label::builder()
                .css_classes([class])
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build()
        };
        let names = one_line("forward-names");
        names.set_accessible_role(gtk::AccessibleRole::Status);
        let hint = gtk::Label::builder()
            .css_classes(["forward-hint"])
            .xalign(0.0)
            .wrap(true)
            .build();
        let keys = gtk::Box::builder().css_classes(["forward-hint"]).build();
        let keys_do = gtk::Label::new(None);
        keys.append(&key_caps("Ctrl+Enter"));
        keys.append(&keys_do);
        let summary = column(&["forward-summary"]);
        summary.set_hexpand(true);
        summary.set_valign(gtk::Align::Center);
        summary.append(&names);
        summary.append(&hint);
        summary.append(&keys);

        let with_icon = |button: &gtk::Button, icon: &Icon, text: &gtk::Label| {
            let line = crate::parts::row(&[icon.upcast_ref(), text.upcast_ref()]);
            line.set_halign(gtk::Align::Center);
            button.set_child(Some(&line));
        };
        let cancel = button("Cancel", Variant::Ghost);
        let back = button("", Variant::Ghost);
        with_icon(
            &back,
            &Icon::new(Shape::ArrowLeft, 16),
            &gtk::Label::new(Some("Back")),
        );
        let main = button("", Variant::Primary);
        let (main_icon, main_text) = (Icon::new(Shape::Send, 16), gtk::Label::new(None));
        with_icon(&main, &main_icon, &main_text);
        frame.show_footer(true);
        frame.footer.append(&summary);
        for button in [&cancel, &back, &main] {
            button.set_valign(gtk::Align::Center);
            frame.footer.append(button);
        }
        Self {
            names,
            hint,
            keys,
            keys_do,
            cancel,
            back,
            main,
            main_icon,
            main_text,
        }
    }

    fn draw(&self, view: &ForwardView) {
        let names = view.names.as_deref().unwrap_or("Choose up to 5 chats");
        self.names.set_text(names);
        let read = match view.names {
            Some(_) => format!("{names} ({})", view.count),
            None => names.to_owned(),
        };
        name(&self.names, &read);
        say(&self.hint, view.hint.as_deref());
        self.keys.set_visible(view.hint.is_none());
        let (does, label) = if view.goes_on {
            ("next", "Next")
        } else {
            ("send", "Send")
        };
        self.keys_do.set_text(does);
        let edits = view.step == Step::Edit;
        self.cancel.set_visible(!edits);
        self.back.set_visible(edits);
        self.back.set_sensitive(!view.sending);
        self.main.set_sensitive(view.ready);
        self.main_text
            .set_text(if view.sending { "Sending…" } else { label });
        self.main_icon.set_visible(view.sending || !view.goes_on);
        self.main_icon.set_shape(if view.sending {
            Shape::Loader
        } else {
            Shape::Send
        });
        self.main_icon.mark("spinning", view.sending);
    }
}

impl Forward {
    pub fn new(
        context: &Context,
        chat: &ConversationId,
        messages: &[MessageId],
    ) -> Option<Rc<Self>> {
        let forwarding = Forwarding::new(&context.files, &context.order, chat, messages)?;
        let frame = Frame::of_list(Size::Large);
        frame.body.hook("forward");
        let inner = Rc::new_cyclic(|this: &Weak<Inner>| {
            let on_file = |act: fn(&Forwarding, &_)| {
                let this = this.clone();
                move |key: &_| {
                    if let Some(this) = this.upgrade() {
                        // The button may go, and must not take the focus with it.
                        this.first().grab_focus();
                        act(&this.forwarding, key);
                    }
                }
            };
            let messages = || {
                Messages::new(
                    Rc::new(on_file(Forwarding::leave_out)),
                    Rc::new(on_file(Forwarding::retry)),
                    {
                        let this = this.clone();
                        Rc::new(move |message: &MessageId| {
                            if let Some(this) = this.upgrade() {
                                this.first().grab_focus();
                                this.forwarding.leave_card_out(message);
                            }
                        })
                    },
                )
            };
            let (above, below) = (messages(), messages());
            let with = this.clone();
            let search = move |_: &str| {
                if let Some(this) = with.upgrade() {
                    this.afresh.set(true);
                    this.forwarding.searched();
                    this.draw();
                }
            };
            let with = this.clone();
            let toggle = move |key: &str| {
                if let Some(this) = with.upgrade()
                    && let Some(chat) = ConversationId::parse(key)
                {
                    this.forwarding.toggle(&chat);
                }
            };
            let palette = Palette::new(
                context,
                ["Chats to forward to", "Search chats and contacts", "Chats"],
                search,
                toggle,
            );
            Self::build(context, frame, forwarding, palette, above, below)
        });
        inner.listen();
        inner.draw();
        Some(Rc::new(Self(inner)))
    }

    fn build(
        context: &Context,
        frame: Frame,
        forwarding: Forwarding,
        palette: Palette,
        above: Messages,
        below: Messages,
    ) -> Inner {
        let failure = || said("failed", gtk::AccessibleRole::Alert);
        let failures = [failure(), failure()];
        let notice = said("choice", gtk::AccessibleRole::Status);
        palette.notices.append(&notice);
        palette.notices.append(&failures[0]);
        let pick = column(&[]);
        pick.set_vexpand(true);
        let above_scroller = gtk::ScrolledWindow::builder()
            .css_classes(["forwarded-above"])
            .child(&above.root)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .build();
        pick.append(&above_scroller);
        pick.append(&palette.root);

        let text = gtk::TextView::builder()
            .css_classes(["area-text"])
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .build();
        name(&text, "Message");
        let field = gtk::ScrolledWindow::builder()
            .css_classes(["area"])
            .child(&text)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .build();
        // It takes the height its text had when it did not know its width yet: ask it again.
        let of = text.downgrade();
        field.vadjustment().connect_upper_notify(move |_| {
            let of = of.clone();
            glib::idle_add_local_once(move || {
                if let Some(text) = of.upgrade() {
                    text.queue_resize();
                }
            });
        });
        let form = column(&["forward-edit"]);
        form.append(&heading("Message"));
        form.append(&field);
        form.append(&below.root);
        form.append(&failures[1]);
        let edit = gtk::ScrolledWindow::builder()
            .child(&form)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .vexpand(true)
            .visible(false)
            .build();
        frame.body.append(&pick);
        frame.body.append(&edit);
        #[allow(clippy::cast_possible_truncation, reason = "a height on a screen")]
        above_scroller.set_max_content_height((168.0 * context.scale()).round() as i32);
        let footer = Footer::new(&frame);
        Inner {
            context: context.clone(),
            frame,
            forwarding,
            pick,
            palette,
            edit,
            text,
            field,
            above,
            below,
            notice,
            failures,
            footer,
            step: Cell::default(),
            due: Cell::default(),
            showing: Cell::default(),
            afresh: Cell::new(true),
            watching: RefCell::default(),
        }
    }
}

impl Dialog for Forward {
    fn frame(&self) -> &Frame {
        &self.0.frame
    }

    fn first(&self) -> gtk::Widget {
        self.0.first()
    }

    fn refresh(&self) -> bool {
        let is_there = self.0.forwarding.refresh();
        if is_there {
            self.0.draw();
        }
        is_there
    }
}

impl Inner {
    /// What the step is about.
    fn first(&self) -> gtk::Widget {
        match self.step.get() {
            Some(Step::Edit) => self.text.clone().upcast(),
            _ => self.palette.text.clone().upcast(),
        }
    }

    fn listen(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        let watching = self.forwarding.changed().subscribe(move |()| {
            if let Some(this) = this.upgrade() {
                this.draw_soon();
            }
        });
        self.watching.replace(Some(watching));
        let this = Rc::downgrade(self);
        self.text.buffer().connect_changed(move |buffer| {
            if let Some(this) = this.upgrade().filter(|this| !this.showing.get()) {
                let (start, end) = buffer.bounds();
                this.forwarding.write(&buffer.text(&start, &end, false));
            }
        });
        let with = self.context.clone();
        self.footer.cancel.connect_clicked(move |_| dismiss(&with));
        let this = Rc::downgrade(self);
        self.footer.back.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.forwarding.back();
            }
        });
        let this = Rc::downgrade(self);
        self.footer.main.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.go_on();
            }
        });
        let keys = gtk::EventControllerKey::new();
        // Before the list, for which Enter is the chat it is on.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, held| {
            let is_enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
            let goes_on = is_enter && held.contains(gdk::ModifierType::CONTROL_MASK);
            if let Some(this) = this.upgrade().filter(|_| goes_on) {
                this.go_on();
            }
            goes_on.into()
        });
        self.frame.body.add_controller(keys);
    }

    fn go_on(&self) {
        // The button may be off from now on, and must not take the focus with it.
        self.first().grab_focus();
        self.forwarding.go_on();
    }

    /// Not from inside of what GTK is doing now: a click on a line changes that line.
    fn draw_soon(self: &Rc<Self>) {
        if self.due.replace(true) {
            return;
        }
        let this = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(this) = this.upgrade() {
                this.due.set(false);
                this.draw();
            }
        });
    }

    fn draw(&self) {
        let view = self.forwarding.view();
        self.frame.say("Forward to", Some(&view.description));
        let edits = view.step == Step::Edit;
        if !edits {
            self.draw_list();
        }
        self.above.draw(&view.messages, true, view.sending);
        self.below.draw(&view.messages, false, view.sending);
        say(&self.notice, view.notice.as_deref());
        for failure in &self.failures {
            say(failure, view.failure.as_deref());
        }
        self.draw_text(&view);
        self.footer.draw(&view);
        let before = self.step.replace(Some(view.step));
        if before == Some(view.step) {
            return;
        }
        self.pick.set_visible(!edits);
        self.edit.set_visible(edits);
        if before.is_some() {
            if edits {
                let buffer = self.text.buffer();
                buffer.place_cursor(&buffer.end_iter());
            }
            self.first().grab_focus();
        }
    }

    fn draw_list(&self) {
        let query = self.palette.query();
        let lines = self.forwarding.list(&query);
        let lines = lines.into_iter().map(|line| match line {
            Listed::Heading(text) => Line::Heading(text.to_owned()),
            Listed::Chat(chat) => Line::Item(Item {
                key: chat.chat.to_string(),
                title: chat.title,
                marks: chat.marks,
                about: About::from(chat.about),
                picture: Picture::Face(chat.face),
                ticked: Some(chat.picked),
            }),
        });
        let afresh = self.afresh.take();
        let nothing = Nothing::from(Forwarding::nothing(&query));
        self.palette.show(lines.collect(), &nothing, afresh);
    }

    fn draw_text(&self, view: &ForwardView) {
        let window = self.frame.root.root().map(|window| window.height());
        if let Some(window) = window {
            #[allow(clippy::cast_possible_truncation, reason = "a height on a screen")]
            let tallest = (f64::from(window) * PART).round() as i32;
            self.field.set_max_content_height(tallest);
        }
        self.text.set_editable(!view.sending);
        self.field.mark("busy", view.sending);
        let Some(message) = view.messages.first() else {
            return;
        };
        let buffer = self.text.buffer();
        let (start, end) = buffer.bounds();
        if buffer.text(&start, &end, false) != message.text {
            self.showing.set(true);
            // There is no undoing into another version of the message.
            buffer.begin_irreversible_action();
            buffer.set_text(&message.text);
            buffer.end_irreversible_action();
            self.showing.set(false);
        }
    }
}
