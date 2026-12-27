//! The commands that go from chat to chat. They need the list as it is shown.

use std::cell::Cell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::commands::{Command, DuplicateCommand, core_ids as ids, default_keybind};
use snowdrop_core::list::Entry;
use snowdrop_core::stores::ui::{Place, Ui};
use snowdrop_domain::ConversationId;

use crate::context::Context;

/// Adds the commands, until the answer is dropped.
pub fn register(context: &Context) -> Result<Vec<Entry>, DuplicateCommand> {
    let add = |id: &'static str, title: &str, run: fn(&Context)| {
        let with = context.clone();
        let command = Command {
            category: Some("Navigation"),
            keybind: default_keybind(id),
            allow_in_inputs: true,
            ..Command::new(id, title, move || run(&with))
        };
        context.app.commands.register(command, "core")
    };
    Ok(vec![
        add(ids::PREV_CONVERSATION, "Previous conversation", |c| {
            step(c, false);
        })?,
        add(ids::NEXT_CONVERSATION, "Next conversation", |c| {
            step(c, true);
        })?,
        add(ids::PREV_UNREAD, "Previous unread conversation", |c| {
            jump(c, false);
        })?,
        add(ids::NEXT_UNREAD, "Next unread conversation", |c| {
            jump(c, true);
        })?,
    ])
}

fn step(context: &Context, forward: bool) {
    if let Some(chat) = context.overview.next_in_list(forward) {
        let place = context.app.stores.ui.get().place().clone();
        open(context, place, &chat);
    }
}

fn jump(context: &Context, forward: bool) {
    if let Some((place, chat)) = context.overview.next_unread(forward) {
        open(context, place, &chat);
    }
}

/// Opens a chat, and the keyboard goes along: from its row to the next, so that one can go on
/// from there, and from anywhere else into the chat.
fn open(context: &Context, place: Place, chat: &ConversationId) {
    let from_row = context.chats.is_on_row();
    let ui = &context.app.stores.ui;
    ui.update(|ui| ui.select_conversation(chat, Some(place)));
    context.overview.catch_up();
    if !(from_row && context.chats.focus_row(chat)) {
        context.go_on_in_chat();
    }
}

/// Takes the keyboard along when another space is opened, whatever opened it.
pub struct Follower {
    context: Context,
    left: Rc<Cell<Option<Left>>>,
    looking: Subscription,
}

/// Where the focus was.
struct Left {
    widget: gtk::Widget,
    region: Region,
}

enum Region {
    Rail,
    Chats,
    Elsewhere,
}

impl Follower {
    /// Has to be there before what shows the open space: after that it is too late to see where
    /// the focus was.
    pub fn new(context: &Context, window: &gtk::Window) -> Self {
        let left: Rc<Cell<Option<Left>>> = Rc::default();
        let (with, window, seen) = (context.clone(), window.downgrade(), Rc::clone(&left));
        let place = |ui: &Ui| ui.place().clone();
        let looking = context.app.stores.ui.watch(place, move |_| {
            let window = window.upgrade();
            let focus = window.and_then(|window| gtk::prelude::GtkWindowExt::focus(&window));
            seen.set(focus.map(|widget| Left {
                region: if with.rail.contains(&widget) {
                    Region::Rail
                } else if with.chats.contains(&widget) {
                    Region::Chats
                } else {
                    Region::Elsewhere
                },
                widget,
            }));
        });
        Self {
            context: context.clone(),
            left,
            looking,
        }
    }

    /// Has to come after it.
    pub fn follow(self) -> [Subscription; 2] {
        let Self {
            context,
            left,
            looking,
        } = self;
        let stores = context.app.stores.clone();
        let place = |ui: &Ui| ui.place().clone();
        let goes_along = Rc::new(move || {
            let Some(left) = left.take() else { return };
            context.overview.catch_up();
            if context.prefers_messages() && context.chat.rows().is_some() {
                context.go_on_in_chat();
                return;
            }
            let is_gone = !left.widget.is_mapped();
            match left.region {
                Region::Rail => {
                    context.rail.focus_open();
                }
                Region::Chats => {
                    context.chats.focus_list();
                }
                Region::Elsewhere if is_gone => {
                    context.chats.focus_list();
                }
                Region::Elsewhere => {}
            }
        });
        let following = stores.ui.watch(place, move |_| {
            // What shows the space may change more while it does, and this is heard before it is
            // done. It has to be before the next frame, when GTK would find a place itself.
            let goes_along = Rc::clone(&goes_along);
            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                goes_along();
                glib::ControlFlow::Break
            });
        });
        [looking, following]
    }
}
