//! The open chat.

mod about;
mod at_hand;
mod bar;
mod commands;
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
use snowdrop_core::Subscription;
use snowdrop_core::stores::ui::{DeleteFor, EditSession, Ui};
use snowdrop_domain::{ConversationId, MessageId};
use snowdrop_list::Align;

use crate::banner::Connection;
use crate::boxed;
use crate::context::Context;
use crate::parts::holds_focus;
use crate::style::Mark;
pub use commands::register;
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

/// The class of what shows a file or a sticker larger.
const OPENS: &str = "opens-attachment";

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
    /// Gives a message the focus, and shows it if it is not in view.
    fn return_to(&self, id: &MessageId);
    /// The focus went elsewhere: a row that was to get it, once it is there, no longer does.
    fn let_go(&self);
    /// Shows a message, unless it is in view already. The focus stays where it is.
    fn show(&self, id: &MessageId);
    /// Has older ones loaded, if there are any.
    fn load_older(&self);
    /// Gives another message the focus. From outside of the list it is the one Tab comes to.
    fn step_to(&self, to: To);
    /// Scrolls by a part of the view, and the focus goes along.
    fn scroll(&self, by: By, down: bool);
    /// Scrolls the message that has the focus to a place in the view.
    fn place(&self, align: Align);
    /// The message something is to be done with: the one that has the focus, which else the one
    /// Tab comes to gets.
    fn at_hand(&self) -> Option<MessageId>;
    /// Opens what is attached to a message, or goes to the one it answers.
    fn open(&self, id: &MessageId);
    /// The keyboard is in one of them, and nothing is open over it.
    fn has_focus(&self) -> bool;
    /// It is in the editor of one.
    fn is_editing(&self) -> bool;
    fn go_to_latest(&self);
    /// Has the user pick an emoji to react to a message with, which gets the focus.
    fn pick_reaction(&self, id: &MessageId);
}

/// Which message to go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Next,
    Previous,
    /// The oldest that is loaded.
    First,
    /// The newest there is.
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    HalfPage,
    Line,
}

/// How the rest of the window gets at the open chat.
#[derive(Clone, Default)]
pub struct Handle {
    open: Rc<RefCell<Option<Parts>>>,
    /// All of it, with its header.
    root: Rc<glib::WeakRef<gtk::Widget>>,
}

struct Parts {
    rows: Rc<dyn Rows>,
    below: Rc<dyn Below>,
}

impl Handle {
    pub fn rows(&self) -> Option<Rc<dyn Rows>> {
        let parts = self.open.borrow();
        parts.as_ref().map(|parts| Rc::clone(&parts.rows))
    }

    /// Has the user go on writing.
    pub fn focus_below(&self) {
        if let Some(rows) = self.rows() {
            rows.let_go();
        }
        if let Some(below) = self.below() {
            below.focus();
        }
    }

    /// Gives the focus to what Tab comes to first, which is in the header.
    pub fn focus_first(&self) -> bool {
        let root = self.root.upgrade();
        root.is_some_and(|root| root.child_focus(gtk::DirectionType::TabForward))
    }

    /// What is below the messages.
    pub fn below(&self) -> Option<Rc<dyn Below>> {
        let parts = self.open.borrow();
        parts.as_ref().map(|parts| Rc::clone(&parts.below))
    }
}

pub struct Chat {
    pub root: gtk::Box,
    body: gtk::Box,
    /// What is beside the messages.
    side: gtk::Box,
    open: Rc<RefCell<Option<Open>>>,
    _empty: Empty,
    _header: Header,
    _members: Panel,
    _search: search::Slot,
    _gallery: gallery::Slot,
    _playing: NowPlaying,
    _trouble: Connection,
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
        context.chat.root.set(Some(root.upcast_ref()));
        let open: Rc<RefCell<Option<Open>>> = Rc::default();
        let header = Header::new(context);
        root.append(&header.root);
        let playing = NowPlaying::new(context);
        root.append(&playing.root);
        let trouble = Connection::new(context);
        root.append(&trouble.root);
        let empty = Empty::new(context);
        let messages = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["chat-box"])
            .build();
        messages.append(header.tag());
        messages.append(&empty.root);
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["chat-column"])
            .build();
        column.append(&messages);
        keep_at_top(
            &root,
            &messages,
            [&header.root, &playing.root, &trouble.root].map(Clone::clone),
        );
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
        let side = gtk::Box::builder().hexpand(false).build();
        side.append(&search.root);
        side.append(&gallery.root);
        side.append(&members.root);
        body.append(&area);
        body.append(&side);
        root.append(&body);
        let (with, inside, shown) = (context.clone(), column, Rc::clone(&open));
        let nothing = empty.root.clone();
        let selected = |ui: &Ui| ui.selected().cloned();
        let watching = context.app.stores.ui.watch(selected, move |chat| {
            let leaves_focus = chat.is_none() && holds_focus(&inside);
            // The one before goes first: it says that nobody reads it any more.
            if let Some(before) = shown.take() {
                messages.remove(&before.pane.root);
                inside.remove(&before.foot.root);
            }
            let now = chat.as_ref().map(|chat| {
                let pane = Pane::new(&with, chat);
                let foot = Foot::new(pane.here());
                Open { pane, foot }
            });
            if let Some(now) = &now {
                messages.append(&now.pane.root);
                inside.append(&now.foot.root);
            }
            nothing.set_visible(now.is_none());
            with.chat.open.replace(now.as_ref().map(|now| Parts {
                rows: now.pane.rows(),
                below: now.foot.below(),
            }));
            shown.replace(now);
            if leaves_focus {
                with.chats.focus_beside_gone();
            }
        });
        release_mark(&root, context);
        Self {
            root,
            body,
            side,
            open,
            _empty: empty,
            _header: header,
            _members: members,
            _search: search,
            _gallery: gallery,
            _playing: playing,
            _trouble: trouble,
            _watching: watching,
        }
    }

    /// What is beside the messages, and what that is in.
    pub fn beside(&self) -> (&gtk::Box, &gtk::Box) {
        (&self.body, &self.side)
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

/// Keeps `parts` over everything of the chat, but in the box of its messages where there is one.
fn keep_at_top(chat: &gtk::Box, messages: &gtk::Box, parts: [gtk::Box; 3]) {
    let messages = messages.clone();
    boxed::follow(chat, move |chat, is_boxed| {
        let Some(chat) = chat.downcast_ref::<gtk::Box>() else {
            return;
        };
        let window = chat.root().and_downcast::<gtk::Window>();
        let focus = window.and_then(|window| gtk::prelude::GtkWindowExt::focus(&window));
        let place = if is_boxed { &messages } else { chat };
        if parts[0].parent().as_ref() == Some(place.upcast_ref()) {
            return;
        }
        // The title stays first in its box.
        let mut after = messages.first_child().filter(|_| is_boxed);
        for part in &parts {
            if let Some(before) = part.parent().and_downcast::<gtk::Box>() {
                before.remove(part);
            }
            place.insert_child_after(part, after.as_ref());
            after = Some(part.clone().upcast());
        }
        if let Some(focus) = focus.filter(|focus| parts.iter().any(|p| focus.is_ancestor(p))) {
            focus.grab_focus();
        }
    });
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
