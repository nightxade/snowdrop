//! What is told about a chat when its name is pressed, and what can be done with it there.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_domain::ConversationId;
use snowdrop_view::menu::Item;
use snowdrop_view::{Details, Setting, ask_for_trust};

use super::header::verified_badge;
use crate::context::Context;
use crate::controls::{Variant, button};
use crate::icon::{Icon, Shape};
use crate::menu::shape_of;
use crate::parts::{Avatar, line, name, row, set_expanded};
use crate::popover::{self, At};
use crate::style::Mark;
use crate::wrap::wrapping;

/// In px.
const WIDTH: f64 = 320.0;

struct About {
    context: Context,
    chat: ConversationId,
    popover: gtk::Popover,
    root: gtk::Box,
    shown: RefCell<Option<Details>>,
}

pub fn open(context: &Context, chat: &ConversationId, from: &gtk::Button) {
    ask_for_trust(&context.app, chat);
    let root = column("about-chat");
    #[allow(clippy::cast_possible_truncation, reason = "a size on a screen")]
    root.set_width_request((WIDTH * context.scale()).round() as i32);
    let title = context.title(chat);
    let about = Rc::new(About {
        context: context.clone(),
        chat: chat.clone(),
        popover: popover::sheet(&format!("About {title}"), &root),
        root,
        shown: RefCell::default(),
    });
    if !about.draw() {
        return;
    }
    let watching = about.watch();
    let button = from.clone();
    let popover = about.popover.clone();
    let is_open = popover::open(&popover, context, from.upcast_ref(), At::Below, move || {
        button.mark("open", false);
        set_expanded(&button, false);
        drop(watching);
    });
    if is_open {
        from.mark("open", true);
        set_expanded(from, true);
        popover::begin(&popover);
    }
}

fn column(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

fn fact(what: &gtk::Widget, value: &str) -> gtk::Box {
    let says = gtk::Label::builder()
        .css_classes(["about-value"])
        .label(value)
        .build();
    what.set_hexpand(true);
    what.set_halign(gtk::Align::Start);
    row(&[what, says.upcast_ref()])
}

fn label(text: &str, class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .label(text)
        .xalign(0.0)
        .build()
}

impl About {
    fn watch(self: &Rc<Self>) -> [Subscription; 3] {
        let stores = &self.context.app.stores;
        let redraw = || {
            let this = Rc::clone(self);
            move || {
                if !this.draw() {
                    this.popover.popdown();
                }
            }
        };
        [
            stores.conversations.subscribe(redraw()),
            stores.contacts.subscribe(redraw()),
            stores.identities.subscribe(redraw()),
        ]
    }

    /// False once the chat is gone.
    fn draw(&self) -> bool {
        let Some(now) = Details::of(&self.context.app, &self.chat) else {
            return false;
        };
        if self.shown.borrow().as_ref() == Some(&now) {
            return true;
        }
        let had_focus = self.root.focus_child().is_some();
        while let Some(before) = self.root.first_child() {
            self.root.remove(&before);
        }
        self.fill(&now);
        self.shown.replace(Some(now));
        if had_focus {
            self.root.child_focus(gtk::DirectionType::TabForward);
        }
        true
    }

    fn fill(&self, now: &Details) {
        let avatar = Avatar::new(48);
        avatar.draw(&now.face);
        let title = line("about-title");
        title.set_text(&now.title);
        // The sign is right after the name, however short that is.
        title.set_max_width_chars(24);
        title.set_hexpand(false);
        let title = row(&[title.upcast_ref()]);
        if now.verified {
            title.append(&verified_badge());
        }
        let names = column("about-names");
        names.set_valign(gtk::Align::Center);
        names.append(&title);
        names.append(&label(&now.meta, "about-meta"));
        let top = row(&[avatar.root.upcast_ref(), names.upcast_ref()]);
        top.add_css_class("about-top");
        self.root.append(&top);

        if let Some(about) = &now.about {
            let about = label(about, "about-text");
            about.set_wrap(true);
            about.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            about.set_max_width_chars(1);
            about.set_hexpand(true);
            self.root.append(&about);
        }

        let facts = column("about-facts");
        let timer = row(&[
            Icon::new(Shape::Timer, 14).upcast_ref(),
            gtk::Label::new(Some("Disappearing messages")).upcast_ref(),
        ]);
        facts.append(&fact(timer.upcast_ref(), &now.timer));
        if let Some((what, value)) = now.note {
            let what = gtk::Label::new(Some(what));
            facts.append(&fact(what.upcast_ref(), value));
        }
        self.root.append(&facts);

        if let Some(safety) = &now.safety {
            let shared = column("about-list");
            shared.append(&self.entry(safety, None));
            self.root.append(&shared);
        }
        if !now.settings.is_empty() {
            let settings = column("about-list");
            settings.set_accessible_role(gtk::AccessibleRole::Group);
            name(&settings, "Group settings");
            for Setting { item, value } in &now.settings {
                settings.append(&self.entry(item, *value));
            }
            self.root.append(&settings);
        }

        let last = wrapping("about-buttons");
        last.append(&self.button(&now.copy, Variant::Secondary, false));
        let danger = |item: &Item| {
            if item.danger {
                Variant::Danger
            } else {
                Variant::Secondary
            }
        };
        for item in [&now.block, &now.leave].into_iter().flatten() {
            last.append(&self.button(item, danger(item), true));
        }
        self.root.append(&last);
    }

    /// A line that opens something.
    fn entry(&self, item: &Item, value: Option<&str>) -> gtk::Button {
        let entry = self.button(item, Variant::Ghost, true);
        if let Some(line) = entry.child().and_downcast::<gtk::Box>() {
            if let Some(text) = line.last_child() {
                text.set_hexpand(true);
                text.set_halign(gtk::Align::Start);
            }
            if let Some(value) = value {
                line.append(&label(value, "about-setting"));
                name(&entry, &format!("{} {value}", item.label));
            }
        }
        entry
    }

    fn button(&self, item: &Item, variant: Variant, closes: bool) -> gtk::Button {
        let button = button("", variant);
        button.add_css_class("small");
        let line = row(&[]);
        if let Some(icon) = item.icon {
            line.append(&Icon::new(shape_of(icon), 14));
        }
        line.append(&gtk::Label::new(Some(&item.label)));
        button.set_child(Some(&line));
        name(&button, &item.label);
        let (context, choice) = (self.context.clone(), item.choice.clone());
        let popover = self.popover.downgrade();
        button.connect_clicked(move |_| {
            if let Some(popover) = popover.upgrade().filter(|_| closes) {
                // First, so that a dialog gives the focus back to the chat and not to this.
                popover.popdown();
            }
            context.choose(&choice);
        });
        button
    }
}
