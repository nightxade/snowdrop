//! The open chat.

mod about;
mod at_hand;
mod bar;
mod dropping;
mod editor;
mod empty;
mod files;
mod foot;
mod found;
mod gallery;
mod header;
mod lines;
mod members;
mod message;
mod now_playing;
mod pane;
mod pills;
mod poll;
mod preview;
mod reactions;
mod search;
mod start;
mod sticker;
mod still;
mod text;
mod writing;

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{EventControllerScrollFlags, glib};
use snowdrop_app::actions::Action;
use snowdrop_core::Subscription;
use snowdrop_core::commands::{
    Command, DuplicateCommand, core_ids as ids, default_keybind, navigation_ids as navigation,
};
use snowdrop_core::list::Entry;
use snowdrop_core::stores::ui::{DeleteFor, EditSession, Ui};
use snowdrop_domain::{ConversationId, MessageId};

use crate::context::Context;
use crate::style::Mark;
use empty::Empty;
pub use foot::Composer;
use foot::{Below, Foot};
use header::Header;
pub use header::verified_badge;
pub use members::Handle as MembersHandle;
use members::Panel;
use now_playing::NowPlaying;
use pane::Pane;
pub use search::Side;

/// What every row of a chat works with.
#[derive(Clone)]
pub struct Here {
    context: Context,
    chat: ConversationId,
    rows: Rc<dyn Rows>,
    /// The edit whose editor had the focus.
    edited: Rc<Cell<Option<EditSession>>>,
}

/// The messages of the open chat, for what is not the list of them.
pub trait Rows {
    /// Goes to a message and shows which one it is.
    fn reveal(&self, id: &MessageId);
    /// Gives a message the focus where it is.
    fn focus(&self, id: &MessageId);
    /// Deletes a message without asking.
    fn delete(&self, id: &MessageId, whom: DeleteFor);
    /// To ask before a message is deleted. The answer gives the focus to one beside it.
    fn after_deleting(&self, id: &MessageId) -> Box<dyn FnOnce()>;
    fn focus_list(&self);
    /// The keyboard is in one of them, and nothing is open over it.
    fn has_focus(&self) -> bool;
    fn go_to_latest(&self);
    /// Has the user pick an emoji to react to a message with, which gets the focus.
    fn pick_reaction(&self, id: &MessageId);
}

/// How the rest of the window gets at the open chat.
#[derive(Clone, Default)]
pub struct Handle(Rc<RefCell<Option<Parts>>>);

struct Parts {
    rows: Rc<dyn Rows>,
    below: Rc<dyn Below>,
}

impl Handle {
    pub fn rows(&self) -> Option<Rc<dyn Rows>> {
        let parts = self.0.borrow();
        parts.as_ref().map(|parts| Rc::clone(&parts.rows))
    }

    /// Has the user go on writing.
    pub fn focus_below(&self) {
        if let Some(below) = self.below() {
            below.focus();
        }
    }

    /// What is below the messages.
    pub fn below(&self) -> Option<Rc<dyn Below>> {
        let parts = self.0.borrow();
        parts.as_ref().map(|parts| Rc::clone(&parts.below))
    }
}

pub struct Chat {
    pub root: gtk::Box,
    open: Rc<RefCell<Option<Open>>>,
    _empty: Empty,
    _header: Header,
    _members: Panel,
    _search: search::Slot,
    _gallery: gallery::Slot,
    _playing: NowPlaying,
    _watching: Subscription,
}

struct Open {
    pane: Pane,
    foot: Foot,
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
        let open: Rc<RefCell<Option<Open>>> = Rc::default();
        let header = Header::new(context);
        root.append(&header.root);
        let playing = NowPlaying::new(context);
        root.append(&playing.root);
        let empty = Empty::new(context);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.append(&empty.root);
        let area = gtk::Overlay::builder()
            .child(&column)
            .hexpand(true)
            .vexpand(true)
            .build();
        dropping::take_files(&area, context);
        let members = Panel::new(context, header.members());
        let search = search::Slot::new(context);
        let gallery = gallery::Slot::new(context, header.gallery());
        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body.append(&area);
        body.append(&search.root);
        body.append(&gallery.root);
        body.append(&members.root);
        root.append(&body);
        let (with, inside, shown) = (context.clone(), column, Rc::clone(&open));
        let nothing = empty.root.clone();
        let selected = |ui: &Ui| ui.selected().cloned();
        let watching = context.app.stores.ui.watch(selected, move |chat| {
            // The one before goes first: it says that nobody reads it any more.
            if let Some(before) = shown.take() {
                inside.remove(&before.pane.root);
                inside.remove(&before.foot.root);
            }
            let now = chat.as_ref().map(|chat| {
                let pane = Pane::new(&with, chat);
                let foot = Foot::new(pane.here());
                Open { pane, foot }
            });
            if let Some(now) = &now {
                inside.append(&now.pane.root);
                inside.append(&now.foot.root);
            }
            nothing.set_visible(now.is_none());
            with.chat.0.replace(now.as_ref().map(|now| Parts {
                rows: now.pane.rows(),
                below: now.foot.below(),
            }));
            shown.replace(now);
        });
        release_mark(&root, context);
        Self {
            root,
            open,
            _empty: empty,
            _header: header,
            _members: members,
            _search: search,
            _gallery: gallery,
            _playing: playing,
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
                    && let Some(open) = &*open.borrow()
                {
                    open.pane.go_to_latest();
                }
            })
        };
        let jump = {
            let stores = stores.clone();
            jump.when(move || stores.ui.get().selected().is_some())
        };
        let with = context.clone();
        let record = Command {
            category: Some("Conversation"),
            keybind: default_keybind(ids::RECORD_VOICE_NOTE),
            allow_in_inputs: true,
            ..Command::new(
                ids::RECORD_VOICE_NOTE,
                "Record a voice message",
                move || {
                    with.on_composer(Composer::record);
                },
            )
        };
        let record = {
            let stores = stores.clone();
            record.when(move || stores.ui.get().selected().is_some())
        };
        let app = Rc::downgrade(&context.app);
        let mark = Command {
            category: Some("Conversation"),
            ..Command::new(
                navigation::MARK_UNREAD,
                "Mark conversation as unread",
                move || {
                    if let Some(app) = app.upgrade() {
                        let chat = app.stores.ui.get().selected().cloned();
                        if let Some(chat) = chat {
                            app.act(Action::MarkUnread(chat));
                        }
                    }
                },
            )
        };
        let mark = mark.when(move || {
            let ui = stores.ui.get();
            let Some(chat) = ui.selected() else {
                return false;
            };
            let unread = stores.conversations.get().unread(chat);
            let local = stores.local.get();
            let marked = local.conversation(chat).is_some_and(|c| c.marked_unread);
            !marked && unread.count == 0 && unread.mentions == 0
        });
        let commands = &context.app.commands;
        Ok(vec![
            commands.register(jump, "core")?,
            commands.register(record, "core")?,
            commands.register(mark, "core")?,
            commands.register(search_command(context), "core")?,
            commands.register(open_search_command(context), "core")?,
            commands.register(gallery_command(context), "core")?,
        ])
    }

    /// Copies the text selected in a message, if there is any.
    pub fn copy(&self) -> bool {
        let text = {
            let open = self.open.borrow();
            open.as_ref().and_then(|open| open.pane.selected())
        };
        if let Some(text) = &text {
            self.root.clipboard().set_text(text);
        }
        text.is_some()
    }
}

fn search_command(context: &Context) -> Command {
    let (side, stores) = (context.side.clone(), context.app.stores.clone());
    let id = ids::SEARCH_CONVERSATION;
    let command = Command {
        category: Some("Conversation"),
        keybind: default_keybind(id),
        allow_in_inputs: true,
        ..Command::new(id, "Search in conversation", move || {
            side.update(|side| *side = side.or_nothing(Side::Search));
        })
    };
    command.when(move || stores.ui.get().selected().is_some())
}

fn gallery_command(context: &Context) -> Command {
    let (side, stores) = (context.side.clone(), context.app.stores.clone());
    let command = Command {
        category: Some("Conversation"),
        ..Command::new(
            navigation::TOGGLE_GALLERY,
            "Media, files & links",
            move || {
                side.update(|side| *side = side.or_nothing(Side::Gallery));
            },
        )
    };
    command.when(move || stores.ui.get().selected().is_some())
}

fn open_search_command(context: &Context) -> Command {
    let (side, stores) = (context.side.clone(), context.app.stores.clone());
    let id = navigation::OPEN_SEARCH;
    let command = Command {
        category: Some("Conversation"),
        hidden: true,
        ..Command::new(id, "Open search in conversation", move || {
            side.update(|side| *side = Side::Search);
        })
    };
    command.when(move || stores.ui.get().selected().is_some())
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
