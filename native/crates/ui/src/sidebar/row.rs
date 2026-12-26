//! One chat in the list.

use std::cell::Cell;

use gtk::prelude::*;
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_view::ChatRow;

use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::keyed::Drawn;
use crate::parts::{Avatar, Badge, line, name, row};
use crate::roving::make_item;
use crate::style::Mark;

/// A row in Home shows a face and the last message; in a space it is one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    Home,
    Channel,
}

/// What a row is drawn from.
pub struct Listed<'a> {
    pub chat: &'a ChatRow,
    pub selected: bool,
}

pub struct Row {
    root: gtk::Overlay,
    pub button: gtk::Button,
    variant: Variant,
    avatar: Avatar,
    pin: Icon,
    title: gtk::Label,
    preview: gtk::Label,
    muted: Icon,
    badge: Badge,
    unread: gtk::Box,
    pub selected: Cell<bool>,
}

impl Row {
    pub fn new(context: &Context, chat: &ChatRow, variant: Variant) -> Self {
        let pin = Icon::new(Shape::Pin, 12);
        pin.add_css_class("pin");
        let title = line("title");
        let title_line = gtk::Box::builder().css_classes(["title-line"]).build();
        title_line.append(&pin);
        title_line.append(&title);
        let preview = line("preview");
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["text"])
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        text.append(&title_line);
        text.append(&preview);
        let muted = Icon::new(Shape::BellOff, 14);
        muted.add_css_class("muted-icon");
        let badge = Badge::new();
        let avatar = Avatar::new(32);
        let face: gtk::Widget = match variant {
            Variant::Home => avatar.root.clone().upcast(),
            Variant::Channel => {
                let glyph = match chat.kind {
                    ConversationKind::Group => Shape::Hash,
                    ConversationKind::Direct => Shape::AtSign,
                };
                let glyph = Icon::new(glyph, 18);
                glyph.add_css_class("glyph");
                glyph.upcast()
            }
        };
        let button = gtk::Button::builder()
            .css_classes(["chat-row", "data-conversation-id"])
            .child(&row(&[
                &face,
                text.upcast_ref(),
                muted.upcast_ref(),
                badge.0.upcast_ref(),
            ]))
            .build();
        make_item(&button);
        let (with, id) = (context.clone(), chat.chat.clone());
        button.connect_clicked(move |_| with.open_chat(&id));

        let unread = gtk::Box::builder()
            .css_classes(["unread-tab"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Center)
            .can_target(false)
            .build();
        let root = gtk::Overlay::builder()
            .child(&button)
            .accessible_role(gtk::AccessibleRole::ListItem)
            .build();
        root.add_overlay(&unread);
        root.hook("conversation-row");
        root.mark_as(
            "variant",
            match variant {
                Variant::Home => "home",
                Variant::Channel => "channel",
            },
        );
        Self {
            root,
            button,
            variant,
            avatar,
            pin,
            title,
            preview,
            muted,
            badge,
            unread,
            selected: Cell::new(false),
        }
    }
}

impl Drawn<Listed<'_>> for Row {
    fn root(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn draw(&self, model: &Listed<'_>) {
        let &Listed { chat, selected } = model;
        self.selected.set(selected);
        name(&self.button, &chat.label());
        self.avatar.draw(&chat.face);
        self.pin.set_visible(chat.pinned);
        self.title.set_text(&chat.title);
        self.preview.set_text(&chat.line);
        self.preview
            .set_visible(self.variant == Variant::Home && !chat.line.is_empty());
        self.preview.mark("typing", chat.typing);
        self.muted
            .set_visible(self.variant == Variant::Channel && chat.muted);
        self.badge.set_count(chat.mentions);
        self.unread.set_visible(chat.unread && !selected);
        for (state, on) in [
            ("selected", selected),
            ("unread", chat.unread),
            ("muted", chat.muted),
            ("pinned", chat.pinned),
            ("request", chat.request == MessageRequestState::Request),
            ("blocked", chat.request == MessageRequestState::Blocked),
        ] {
            self.root.mark(state, on);
        }
    }
}
