//! The bar over a message: what is done most, a click away.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_app::actions::Action;
use snowdrop_app::messages::OnMessage;
use snowdrop_core::stores::ui::DeleteFor;
use snowdrop_domain::{ConversationId, MessageId};
use snowdrop_plugins::ToolKind;
use snowdrop_view::HoverBar;
use snowdrop_view::menu::{Choice, copy_markdown, count_words};

use super::Here;
use crate::icon::Shape;
use crate::menu::{self, Menu, Side};
use crate::parts::{icon_button, name};
use crate::style::Mark;

pub struct Bar {
    pub root: gtk::Box,
    pub shows: HoverBar,
    /// Opens the emoji picker.
    react: Option<gtk::Button>,
    held: Held,
}

/// What its buttons open.
pub struct Opens {
    pub menu: Box<dyn Fn() -> Menu>,
    pub picker: Box<dyn Fn()>,
}

/// Follows whether Ctrl and Shift are held, for which the bar has a button of its own.
struct Held {
    more: gtk::Button,
    delete: Option<gtk::Button>,
    now: Rc<Cell<bool>>,
    keys: gtk::EventControllerKey,
    window: glib::WeakRef<gtk::Window>,
}

impl Bar {
    pub fn new(
        here: &Here,
        id: &MessageId,
        shows: HoverBar,
        opens: Opens,
        window: &gtk::Window,
    ) -> Self {
        let root = gtk::Box::builder()
            .css_classes(["hover-bar"])
            .accessible_role(gtk::AccessibleRole::Toolbar)
            .build();
        root.hook("hover-bar");
        name(&root, "Message actions");
        let button = |shape, label: &str, choice: Choice| {
            let button = icon_button(shape, label, "");
            does(&button, here, choice);
            root.append(&button);
        };
        let on = |what| Choice::Act(on_message(&here.chat, id, what));
        if let Some(label) = shows.retry {
            let nonce = here.context.app.message(&here.chat, id);
            if let Some(nonce) = nonce.and_then(|message| message.nonce.clone()) {
                button(Shape::RotateCw, label, Choice::Act(Action::Retry(nonce)));
            }
        }
        let mut react = None;
        if let Some(reactions) = &shows.reactions {
            for emoji in reactions {
                let quick = gtk::Button::builder()
                    .css_classes(["quick-reaction"])
                    .label(emoji)
                    .valign(gtk::Align::Center)
                    .build();
                crate::parts::set_label(&quick, &format!("React with {emoji}"));
                does(&quick, here, on(OnMessage::React(emoji.clone())));
                root.append(&quick);
            }
            let add = icon_button(Shape::SmilePlus, "Add reaction", "");
            add.connect_clicked(move |_| (opens.picker)());
            root.append(&add);
            react = Some(add);
            let divider = gtk::Box::builder()
                .css_classes(["bar-divider"])
                .valign(gtk::Align::Center)
                .build();
            root.append(&divider);
        }
        if shows.reply {
            button(Shape::Reply, "Reply", on(OnMessage::Reply));
        }
        if shows.edit {
            button(Shape::Pencil, "Edit", on(OnMessage::Edit));
        }
        for tool in &shows.tools {
            let Some(message) = here.context.app.message(&here.chat, id) else {
                break;
            };
            match tool {
                ToolKind::CopyMarkdown => {
                    let copy = copy_markdown(&here.context.app, &message);
                    button(Shape::ClipboardCopy, "Copy as Markdown", copy);
                }
                ToolKind::CountWords => {
                    button(Shape::Sigma, "Word count", count_words(&message));
                }
            }
        }
        let more = icon_button(Shape::Ellipsis, "More", "");
        menu::on_click(&more, &here.context, Side::BottomEnd, move |_| {
            (opens.menu)()
        });
        root.append(&more);
        let delete = shows.delete.map(|whom| {
            let delete = quick_delete(here, id, whom);
            root.append(&delete);
            delete
        });
        let held = Held::new(more, delete, window);
        Self {
            root,
            shows,
            react,
            held,
        }
    }

    /// The keyboard goes through its buttons, once it is in the message.
    pub fn set_reachable(&self, reachable: bool) {
        let mut child = self.root.first_child();
        while let Some(button) = child {
            child = button.next_sibling();
            button.set_focusable(reachable && button.is::<gtk::Button>());
        }
    }

    pub fn keys_held(&self, held: gdk::ModifierType) {
        self.held.set(held);
    }

    /// Where the emoji picker opens, if there are reactions.
    pub fn react(&self) -> Option<&gtk::Button> {
        self.react.as_ref()
    }

    pub fn is_more_open(&self) -> bool {
        self.held.more.has_css_class("data-active")
    }

    pub fn set_more_open(&self, open: bool) {
        self.held.more.mark("active", open);
    }
}

fn does(button: &gtk::Button, here: &Here, choice: Choice) {
    let context = here.context.clone();
    button.connect_clicked(move |_| context.choose(&choice));
}

fn on_message(chat: &ConversationId, id: &MessageId, what: OnMessage) -> Action {
    Action::Message(chat.clone(), id.clone(), what)
}

/// Deletes the message without asking.
fn quick_delete(here: &Here, id: &MessageId, whom: DeleteFor) -> gtk::Button {
    let label = match whom {
        DeleteFor::Me => "Delete for me",
        DeleteFor::Everyone | DeleteFor::EveryoneAsAdmin => "Delete for everyone",
    };
    let button = icon_button(Shape::Trash, label, "danger");
    let (rows, id) = (Rc::clone(&here.rows), id.clone());
    button.connect_clicked(move |_| rows.delete(&id, whom));
    button
}

/// Ctrl with Shift, and not Shift alone. With Alt it is another shortcut.
pub fn is_quick_delete(held: gdk::ModifierType) -> bool {
    use gdk::ModifierType as Held;
    let control = Held::CONTROL_MASK | Held::META_MASK | Held::SUPER_MASK;
    held.intersects(control) && held.contains(Held::SHIFT_MASK) && !held.contains(Held::ALT_MASK)
}

impl Held {
    fn new(more: gtk::Button, delete: Option<gtk::Button>, window: &gtk::Window) -> Self {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Self {
            more,
            delete,
            now: Rc::default(),
            keys,
            window: window.downgrade(),
        };
        this.show();
        let (more, delete, now) = (this.more.clone(), this.delete.clone(), Rc::clone(&this.now));
        this.keys.connect_modifiers(move |_, held| {
            now.set(is_quick_delete(held));
            show(&more, delete.as_ref(), now.get());
            glib::Propagation::Proceed
        });
        window.add_controller(this.keys.clone());
        this
    }

    fn set(&self, held: gdk::ModifierType) {
        let quick = is_quick_delete(held);
        if self.now.replace(quick) != quick {
            self.show();
        }
    }

    fn show(&self) {
        show(&self.more, self.delete.as_ref(), self.now.get());
    }
}

fn show(more: &gtk::Button, delete: Option<&gtk::Button>, quick: bool) {
    more.set_visible(!quick || delete.is_none());
    if let Some(delete) = delete {
        delete.set_visible(quick);
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(window) = self.window.upgrade() {
            window.remove_controller(&self.keys);
        }
    }
}
