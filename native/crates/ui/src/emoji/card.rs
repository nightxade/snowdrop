//! An emoji someone else sent: what it looks like, and a way to have it in the collection.

use std::cell::{Cell, RefCell};
use std::mem::{Discriminant, discriminant};
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_domain::ConversationId;
use snowdrop_domain::message::Attachment;
use snowdrop_pictures::Room;
use snowdrop_view::emoji::{CardView, EmojiCard};

use crate::context::Context;
use crate::controls::{Line, Variant, button, heading};
use crate::icon::{Icon, Shape};
use crate::parts::{holds_focus, name, row};
use crate::picture::{Picture, SPARE};
use crate::popover::{self, At, GAP};

/// The most of its picture, in px of the design.
const SIDE: u32 = 48;
const HINT: &str = "1–32 lowercase letters, numbers, +, - or _.";

/// Opens the card of an emoji at its picture in a message.
pub fn open(
    context: &Context,
    from: &gtk::Button,
    chat: &ConversationId,
    emoji: &str,
    file: &Attachment,
) {
    let card = Card::new(context, chat, emoji, file);
    let popover = popover::sheet(&format!("Custom emoji :{emoji}:"), card.root());
    popover.add_css_class("emoji-card-popover");
    let shown = card.clone();
    // The card lives as long as this is open.
    let closed = move || drop(card);
    if popover::open(&popover, context, from.upcast_ref(), At::Above(GAP), closed) {
        shown.first().grab_focus();
    }
}

/// Cheap to clone.
#[derive(Clone)]
pub struct Card(Rc<Inner>);

struct Inner {
    root: gtk::Box,
    model: EmojiCard,
    preview: gtk::Box,
    picture: Picture,
    /// What is below its head, which is made anew when there is something else to say.
    says: gtk::Box,
    drawn: Cell<Option<Discriminant<CardView>>>,
    rename: Line,
    add: gtk::Button,
    error: gtk::Label,
    /// Where the user goes on, if there is something to do.
    main: RefCell<Option<gtk::Widget>>,
}

impl Card {
    pub fn new(context: &Context, chat: &ConversationId, emoji: &str, file: &Attachment) -> Self {
        let inner = Rc::new_cyclic(|this| {
            let this: std::rc::Weak<Inner> = this.clone();
            let changed = move || {
                if let Some(this) = this.upgrade() {
                    this.draw();
                }
            };
            let vertical = |class: &str| {
                gtk::Box::builder()
                    .orientation(gtk::Orientation::Vertical)
                    .css_classes([class])
                    .build()
            };
            let root = vertical("emoji-card");
            root.set_accessible_role(gtk::AccessibleRole::Group);
            name(&root, &format!("Custom emoji :{emoji}:"));
            let preview = gtk::Box::builder()
                .css_classes(["emoji-card-preview"])
                // The picture in it takes all of this box, and no more.
                .hexpand(false)
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            let token = crate::parts::line("emoji-card-name");
            token.set_text(&format!(":{emoji}:"));
            let head = gtk::Box::builder().css_classes(["emoji-card-head"]).build();
            head.append(&preview);
            head.append(&token);
            let says = vertical("emoji-card-says");
            root.append(&head);
            root.append(&says);
            let error = note("emoji-card-error", "");
            error.set_accessible_role(gtk::AccessibleRole::Alert);
            Inner {
                root,
                model: EmojiCard::new(&context.own_emoji, chat, emoji, file, changed),
                preview,
                picture: Picture::new(gtk::ContentFit::ScaleDown),
                says,
                drawn: Cell::default(),
                rename: Line::new("Name", ""),
                add: button("", Variant::Primary),
                error,
                main: RefCell::default(),
            }
        });
        inner.add.add_css_class("small");
        inner.add.set_halign(gtk::Align::Start);
        let this = Rc::downgrade(&inner);
        inner.add.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.model.add();
            }
        });
        let this = Rc::downgrade(&inner);
        inner.rename.text.connect_activate(move |_| {
            if let Some(this) = this.upgrade() {
                this.model.add();
            }
        });
        let this = Rc::downgrade(&inner);
        inner.rename.on_change(move |now| {
            if let Some(this) = this.upgrade() {
                this.model.rename(now);
            }
        });
        inner.draw();
        Self(inner)
    }

    pub fn root(&self) -> &gtk::Box {
        &self.0.root
    }

    /// Where the user starts.
    pub fn first(&self) -> gtk::Widget {
        let main = self.0.main.borrow().clone();
        main.unwrap_or_else(|| self.0.root.clone().upcast())
    }
}

impl Inner {
    fn draw(self: &Rc<Self>) {
        let now = self.model.view();
        let kind = Some(discriminant(&now));
        if self.drawn.get() != kind {
            let had_focus = self.root.is_focus() || holds_focus(&self.root);
            self.drawn.set(kind);
            self.make(&now);
            if had_focus {
                let main = self.main.borrow().clone();
                main.unwrap_or_else(|| self.root.clone().upcast())
                    .grab_focus();
            }
        }
        let error = self.model.error();
        self.error.set_text(error.as_deref().unwrap_or_default());
        self.error.set_visible(error.is_some());
        let mut label = "Add to my emoji".to_owned();
        self.add.set_sensitive(true);
        if let CardView::Rename { name, problem } = &now {
            self.rename.set_text(name);
            let problem = error.as_deref().or(*problem);
            self.rename
                .say(Some(problem.unwrap_or(HINT)), problem.is_some());
            self.error.set_visible(false);
            if problem.is_none() {
                label = format!("Add as :{name}:");
            }
            self.add.set_sensitive(problem.is_none() || error.is_some());
        }
        let line = row(&[
            Icon::new(Shape::SmilePlus, 14).upcast_ref(),
            gtk::Label::new(Some(&label)).upcast_ref(),
        ]);
        self.add.set_child(Some(&line));
        name(&self.add, &label);
    }

    /// Makes the card for another kind of news.
    fn make(self: &Rc<Self>, now: &CardView) {
        while let Some(part) = self.says.first_child() {
            self.says.remove(&part);
        }
        self.show_picture(now);
        let status = |label: gtk::Label| {
            label.set_accessible_role(gtk::AccessibleRole::Status);
            self.says.append(&label);
        };
        let main: Option<gtk::Widget> = match now {
            CardView::Loading => {
                status(note("hint", "Checking image…"));
                None
            }
            CardView::Unavailable => {
                let failed = note("hint", "Couldn’t load this emoji.");
                failed.set_accessible_role(gtk::AccessibleRole::Alert);
                self.says.append(&failed);
                let again = button("Try again", Variant::Secondary);
                again.add_css_class("small");
                again.set_halign(gtk::Align::Start);
                let this = Rc::downgrade(self);
                again.connect_clicked(move |_| {
                    if let Some(this) = this.upgrade() {
                        this.model.try_again();
                    }
                });
                self.says.append(&again);
                Some(again.upcast())
            }
            CardView::Refused(why) => {
                status(note("hint", why.of_received()));
                None
            }
            CardView::Have(as_name) => {
                self.done(&if as_name == self.model.name() {
                    "Already in your emoji".to_owned()
                } else {
                    format!("Already in your emoji as :{as_name}:")
                });
                None
            }
            CardView::Added(as_name) => {
                self.done(&format!("Added. Type :{as_name}: to use it."));
                None
            }
            CardView::Add => {
                self.says.append(&self.add);
                self.says.append(&self.error);
                Some(self.add.clone().upcast())
            }
            CardView::Rename { .. } => {
                let taken = format!(
                    "You already have a different :{}:. Add this one under another name.",
                    self.model.name()
                );
                status(note("hint", &taken));
                self.says.append(&heading("Name"));
                self.says.append(&self.rename.root);
                self.says.append(&self.add);
                Some(self.rename.text.clone().upcast())
            }
        };
        // With nothing to do in it the card itself has the focus, and else it is no stop for Tab.
        self.root.set_focusable(main.is_none());
        self.main.replace(main);
    }

    fn show_picture(self: &Rc<Self>, now: &CardView) {
        while let Some(part) = self.preview.first_child() {
            self.preview.remove(&part);
        }
        let centred = |widget: &gtk::Widget| {
            widget.set_halign(gtk::Align::Center);
            widget.set_valign(gtk::Align::Center);
            widget.set_hexpand(true);
        };
        if let Some(media) = self.model.picture() {
            let screen = u32::try_from(self.root.scale_factor()).unwrap_or(1) * SPARE;
            let room = Room::Within(SIDE * screen, SIDE * screen);
            self.picture.show(media, room, |_| {});
            self.preview.append(&self.picture.root);
        } else if *now == CardView::Loading {
            let coming = gtk::Box::builder()
                .css_classes(["skeleton"])
                .hexpand(true)
                .build();
            self.preview.append(&coming);
        } else {
            let none = Icon::new(Shape::ImageOff, 24);
            centred(none.upcast_ref());
            self.preview.append(&none);
        }
    }

    fn done(&self, says: &str) {
        let line = gtk::Box::builder().css_classes(["emoji-card-done"]).build();
        line.set_accessible_role(gtk::AccessibleRole::Status);
        line.append(&Icon::new(Shape::Check, 16));
        line.append(&note("", says));
        self.says.append(&line);
        let priority = gtk::AccessibleAnnouncementPriority::Medium;
        self.root.announce(says, priority);
    }
}

fn note(class: &str, says: &str) -> gtk::Label {
    let note = gtk::Label::builder()
        .label(says)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .natural_wrap_mode(gtk::NaturalWrapMode::None)
        .xalign(0.0)
        .build();
    if !class.is_empty() {
        note.add_css_class(class);
    }
    note
}
