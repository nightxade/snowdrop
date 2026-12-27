//! The open chat.

mod lines;
mod message;
mod pane;
mod text;

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::stores::ui::Ui;
use snowdrop_domain::{ConversationId, MessageId};

use crate::context::Context;
use crate::style::Mark;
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
        let (with, inside, shown) = (context.clone(), root.clone(), Rc::clone(&open));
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
            shown.replace(pane);
        });
        Self {
            root,
            open,
            _watching: watching,
        }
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
