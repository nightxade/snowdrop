//! The reactions under a message. Pressing one joins it or takes the user's own back.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_app::actions::Action;
use snowdrop_app::messages::OnMessage;
use snowdrop_domain::MessageId;
use snowdrop_view::Reacted;

use super::Here;
use crate::emoji;
use crate::icon::{Icon, Shape};
use crate::keyed::{Drawn, Keyed};
use crate::parts::name;
use crate::popover::{self, At};
use crate::style::Mark;
use crate::wrap::wrapping;

/// Between the emoji picker and its button.
const GAP: i32 = 8;

pub struct Reactions {
    pub root: gtk::Box,
    here: Here,
    /// The message they are under, which is known by another id once it is sent.
    id: Rc<RefCell<Option<MessageId>>>,
    pills: RefCell<Keyed<String, Pill>>,
    picker: Rc<Picker>,
}

/// The button that offers all the others.
struct Picker {
    button: gtk::Button,
    open: RefCell<Option<gtk::Popover>>,
}

struct Pill {
    root: gtk::Button,
    count: gtk::Label,
}

impl Reactions {
    pub fn new(here: &Here) -> Self {
        let root = wrapping("reactions");
        root.set_accessible_role(gtk::AccessibleRole::Group);
        name(&root, "Reactions");
        root.set_visible(false);
        let button = gtk::Button::builder()
            .css_classes(["add-reaction"])
            .child(&Icon::new(Shape::SmilePlus, 16))
            .focusable(false)
            .build();
        name(&button, "Add reaction");
        root.append(&button);
        let picker = Rc::new(Picker {
            button,
            open: RefCell::default(),
        });
        let id = Rc::default();
        let this = Self {
            pills: RefCell::new(Keyed::new(root.clone())),
            root,
            here: here.clone(),
            id,
            picker,
        };
        this.offer();
        this
    }

    fn react(&self) -> impl Fn(&str) + Clone + 'static {
        let (here, id) = (self.here.clone(), Rc::clone(&self.id));
        move |emoji| {
            if let Some(id) = id.borrow().clone() {
                let react = OnMessage::React(emoji.to_owned());
                let react = Action::Message(here.chat.clone(), id, react);
                here.context.app.act(react);
            }
        }
    }

    fn offer(&self) {
        let (react, context) = (self.react(), self.here.context.clone());
        let picker = Rc::downgrade(&self.picker);
        self.picker.button.connect_clicked(move |button| {
            let Some(this) = picker.upgrade() else { return };
            let closing = picker.clone();
            let closed = move || {
                if let Some(this) = closing.upgrade() {
                    this.open.take();
                    this.button.mark("open", false);
                }
            };
            let at = At::Above(GAP);
            let open = emoji::open(&context, button.upcast_ref(), at, react.clone(), closed);
            button.mark("open", open.is_some());
            this.open.replace(open);
        });
    }

    /// The focus of one that goes is handed on: to the next, else the one before it, else to
    /// `leave`, for there is none left.
    pub fn draw(&self, id: &MessageId, now: &[Reacted], leave: impl FnOnce()) {
        self.id.replace(Some(id.clone()));
        let mut pills = self.pills.borrow_mut();
        let shown = pills.shown();
        let stays = |(emoji, _): &&(String, Pill)| now.iter().any(|r| r.emoji == *emoji);
        let focused = shown.iter().position(|(_, pill)| pill.root.is_focus());
        if let Some(at) = focused.filter(|at| !stays(&&shown[*at])) {
            let (earlier, later) = shown.split_at(at);
            match later.iter().chain(earlier.iter().rev()).find(stays) {
                Some((_, heir)) => drop(heir.root.grab_focus()),
                None => leave(),
            }
        }
        let models = now.iter().map(|reacted| (reacted.emoji.clone(), reacted));
        pills.show(models, |reacted| Pill::new(&reacted.emoji, self.react()));
        self.root.set_visible(!now.is_empty());
        if now.is_empty() {
            self.picker.close();
        }
    }
}

impl Picker {
    fn close(&self) {
        let open = self.open.take();
        if let Some(open) = open {
            open.popdown();
        }
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        if let Some(open) = self.open.take() {
            popover::close_soon(&open);
        }
    }
}

impl Pill {
    fn new(emoji: &str, react: impl Fn(&str) + 'static) -> Self {
        let picture = gtk::Label::builder()
            .css_classes(["reaction-emoji"])
            // It is one emoji. Nothing a sender makes up may widen it past this.
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(6)
            .label(emoji)
            .build();
        let count = gtk::Label::builder()
            .css_classes(["reaction-count"])
            .build();
        let line = crate::parts::row(&[picture.upcast_ref(), count.upcast_ref()]);
        let root = gtk::Button::builder()
            .css_classes(["reaction"])
            .child(&line)
            .focusable(false)
            .build();
        let emoji = emoji.to_owned();
        root.connect_clicked(move |_| react(&emoji));
        Self { root, count }
    }
}

impl Drawn<Reacted> for Pill {
    fn root(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn draw(&self, now: &Reacted) {
        self.count.set_text(&now.count.to_string());
        self.root.mark("mine", now.mine);
        self.root.set_tooltip_text(Some(&now.tooltip()));
        name(&self.root, &now.label());
    }
}
