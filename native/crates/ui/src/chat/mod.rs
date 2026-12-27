//! The open chat.

mod empty;
mod lines;
mod message;
mod pane;
mod pills;
mod start;
mod text;

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{EventControllerScrollFlags, glib};
use snowdrop_core::Subscription;
use snowdrop_core::commands::{Command, DuplicateCommand, core_ids as ids, default_keybind};
use snowdrop_core::list::Entry;
use snowdrop_core::stores::ui::Ui;
use snowdrop_domain::{ConversationId, MessageId};

use crate::context::Context;
use crate::style::Mark;
use empty::Empty;
use pane::Pane;

/// What every row of a chat works with.
#[derive(Clone)]
struct Here {
    context: Context,
    chat: ConversationId,
    /// Goes to a message of the chat and shows which one it is.
    reveal: Rc<dyn Fn(&MessageId)>,
}

pub struct Chat {
    pub root: gtk::Box,
    open: Rc<RefCell<Option<Pane>>>,
    _empty: Empty,
    _watching: Subscription,
}

impl fmt::Debug for Chat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Chat").finish_non_exhaustive()
    }
}

impl Chat {
    pub fn new(context: &Context) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .build();
        root.hook("chat");
        let open: Rc<RefCell<Option<Pane>>> = Rc::default();
        let empty = Empty::new(context);
        root.append(&empty.root);
        let (with, inside, shown) = (context.clone(), root.clone(), Rc::clone(&open));
        let nothing = empty.root.clone();
        let selected = |ui: &Ui| ui.selected().cloned();
        let watching = context.app.stores.ui.watch(selected, move |chat| {
            // The one before goes first: it says that nobody reads it any more.
            if let Some(before) = shown.take() {
                inside.remove(&before.root);
            }
            let pane = chat.as_ref().map(|chat| Pane::new(&with, chat));
            if let Some(pane) = &pane {
                inside.append(&pane.root);
            }
            nothing.set_visible(pane.is_none());
            shown.replace(pane);
        });
        release_mark(&root, context);
        Self {
            root,
            open,
            _empty: empty,
            _watching: watching,
        }
    }

    /// Adds the commands about the open chat, until the answer is dropped.
    pub fn register(&self, context: &Context) -> Result<Vec<Entry>, DuplicateCommand> {
        let (stores, open) = (context.app.stores.clone(), Rc::downgrade(&self.open));
        let jump = Command {
            category: Some("Conversation"),
            keybind: default_keybind(ids::JUMP_TO_PRESENT),
            allow_in_inputs: true,
            ..Command::new(ids::JUMP_TO_PRESENT, "Jump to latest", move || {
                if let Some(open) = open.upgrade()
                    && let Some(pane) = &*open.borrow()
                {
                    pane.go_to_latest();
                }
            })
        };
        let jump = jump.when(move || stores.ui.get().selected().is_some());
        Ok(vec![context.app.commands.register(jump, "core")?])
    }

    /// Copies the text selected in a message, if there is any.
    pub fn copy(&self) -> bool {
        let text = self.open.borrow().as_ref().and_then(Pane::selected);
        if let Some(text) = &text {
            self.root.clipboard().set_text(text);
        }
        text.is_some()
    }
}

/// A chat the user marked as unread stays so until they do something in it: scroll, press or type.
fn release_mark(column: &gtk::Box, context: &Context) {
    let release = || {
        let stores = context.app.stores.clone();
        move || {
            let chat = stores.ui.get().selected().cloned();
            let marked = chat.filter(|chat| {
                let local = stores.local.get();
                local.conversation(chat).is_some_and(|c| c.marked_unread)
            });
            if let Some(chat) = marked {
                stores.local.update(|l| l.set_marked_unread(&chat, false));
            }
        }
    };
    let phase = gtk::PropagationPhase::Capture;
    let wheel = gtk::EventControllerScroll::new(EventControllerScrollFlags::BOTH_AXES);
    wheel.set_propagation_phase(phase);
    let scrolled = release();
    wheel.connect_scroll(move |_, _, _| {
        scrolled();
        glib::Propagation::Proceed
    });
    column.add_controller(wheel);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(phase);
    let typed = release();
    keys.connect_key_pressed(move |_, _, _, _| {
        typed();
        glib::Propagation::Proceed
    });
    column.add_controller(keys);
    let press = gtk::GestureClick::builder()
        .button(0)
        .propagation_phase(phase)
        .build();
    let pressed = release();
    press.connect_pressed(move |_, _, _, _| pressed());
    column.add_controller(press);
}
