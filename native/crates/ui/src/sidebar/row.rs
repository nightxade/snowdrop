//! One chat in the list.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_app::actions::Action;
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_view::ChatRow;
use snowdrop_view::menu::chat_menu;

use super::carried::Chat;
use crate::avatar::Avatar;
use crate::boxed::{self, Unboxed};
use crate::context::Context;
use crate::drag::on_drag;
use crate::icon::{Icon, Shape};
use crate::keyed::Drawn;
use crate::menu::{self, Menu, Side};
use crate::parts::{Badge, hover_button, line, name, row, set_label};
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
    /// In the boxed layout: which row is open, a request or blocked.
    sign: gtk::Label,
    pin: Icon,
    title: gtk::Label,
    preview: gtk::Label,
    /// Where that is shown.
    below: Unboxed,
    muted: Icon,
    badge: Badge,
    unread: Unboxed,
    archive: gtk::Button,
    archived: Rc<Cell<bool>>,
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
        let avatar = Avatar::new(&context.portraits, 32);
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
        boxed::never(&face);
        let sign = boxed::sign("row-mark", "");
        sign.set_xalign(0.0);
        let button = gtk::Button::builder()
            .css_classes(["chat-row", "data-conversation-id"])
            .child(&row(&[
                sign.upcast_ref(),
                &face,
                text.upcast_ref(),
                muted.upcast_ref(),
                badge.root.upcast_ref(),
            ]))
            .build();
        make_item(&button);
        let (with, id) = (context.clone(), chat.chat.clone());
        button.connect_clicked(move |_| with.open_chat(&id));

        let archived = Rc::new(Cell::new(chat.archived));
        let (actions, archive) = actions(context, chat, &button, &archived);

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
        root.add_overlay(&actions);
        root.hook("conversation-row");
        root.mark_as(
            "variant",
            match variant {
                Variant::Home => "home",
                Variant::Channel => "channel",
            },
        );
        // In Home a chat with one person has no place to go to.
        if !chat.archived && (variant == Variant::Channel || chat.kind == ConversationKind::Group) {
            let (id, of) = (chat.chat.clone(), root.downgrade());
            on_drag(&button, context, move |context| {
                Some(Rc::new(Chat::new(context, &id, &of.upgrade()?)))
            });
        }
        let row = Self {
            root,
            button,
            variant,
            avatar,
            sign,
            pin,
            title,
            below: Unboxed::new(&preview),
            preview,
            muted,
            badge,
            unread: Unboxed::new(&unread),
            archive,
            archived,
            selected: Cell::new(false),
        };
        row.draw_archive();
        row
    }
}

/// The buttons that come up over the row, the last of them for the archive; and the row's menu.
fn actions(
    context: &Context,
    chat: &ChatRow,
    row: &gtk::Button,
    archived: &Rc<Cell<bool>>,
) -> (gtk::Box, gtk::Button) {
    let id = chat.chat.clone();
    let options = move |context: &Context| {
        Menu::new(
            format!("{} options", context.title(&id)),
            chat_menu(&context.app, &id),
        )
    };
    menu::on_right_click(row, context, options.clone());
    let more = hover_button(Shape::Ellipsis, "More options");
    menu::on_click(&more, context, Side::Right, options);

    let archive = hover_button(Shape::X, "Archive");
    let (context, id, archived) = (context.clone(), chat.chat.clone(), Rc::clone(archived));
    archive.connect_clicked(move |_| {
        context.app.act(if archived.get() {
            Action::Unarchive(id.clone())
        } else {
            Action::Archive(id.clone())
        });
    });

    let actions = gtk::Box::builder()
        .css_classes(["row-actions"])
        .halign(gtk::Align::End)
        .valign(gtk::Align::Center)
        .build();
    actions.append(&more);
    actions.append(&archive);
    (actions, archive)
}

impl Row {
    fn draw_archive(&self) {
        let archived = self.archived.get();
        let (shape, label) = if archived {
            (Shape::ArchiveRestore, "Unarchive")
        } else {
            (Shape::X, "Archive")
        };
        self.archive.set_child(Some(&Icon::new(shape, 20)));
        set_label(&self.archive, label);
        // In a space it is in the menu only.
        self.archive
            .set_visible(archived || self.variant == Variant::Home);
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
        self.below
            .set_visible(self.variant == Variant::Home && !chat.line.is_empty());
        self.preview.mark("typing", chat.typing);
        self.muted
            .set_visible(self.variant == Variant::Channel && chat.muted);
        self.badge.set_count(chat.mentions);
        self.unread.set_visible(chat.unread && !selected);
        if self.archived.replace(chat.archived) != chat.archived {
            self.draw_archive();
        }
        self.sign.set_text(match chat.request {
            _ if selected => ">",
            MessageRequestState::Request => "?",
            MessageRequestState::Blocked => "x",
            MessageRequestState::Accepted => "",
        });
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
