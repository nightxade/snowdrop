//! What is behind a dialog or the viewer: the keyboard does not get there until that closes.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::Runtime;
use snowdrop_domain::ids::Millis;
use snowdrop_list::List;

use crate::arrange::Scale;
use crate::style::Mark;
use crate::{chat, keep_focus, sidebar};

/// As long as desktops allow between the two clicks of a double-click: a click that soon after
/// was not meant for what is in front.
const STRAY: Millis = 400;

#[derive(Clone, Copy)]
enum Part {
    Messages,
    Below,
}

/// What the layers in front have to know of the rest.
#[derive(Clone)]
pub struct Around {
    pub runtime: Runtime,
    pub scale: Scale,
    pub chat: chat::Handle,
    pub chats: sidebar::Handle,
}

pub struct Behind {
    runtime: Runtime,
    chat: chat::Handle,
    chats: sidebar::Handle,
    root: gtk::Widget,
    since: Cell<Option<Millis>>,
    /// What had the focus, and gets it back.
    opener: glib::WeakRef<gtk::Widget>,
    /// Where in the chat it was, whose parts may go meanwhile.
    from: Cell<Option<Part>>,
}

/// How a panel over the chat lets the keyboard get back there before it goes.
#[derive(Clone, Default)]
pub struct Handle(pub Rc<RefCell<Weak<Behind>>>);

impl Handle {
    /// A panel is over the chat.
    pub fn is_cut_off(&self) -> bool {
        let behind = self.0.borrow().upgrade();
        behind.is_some_and(|behind| behind.is_cut_off())
    }

    pub fn let_in(&self) {
        let behind = self.0.borrow().upgrade();
        if let Some(behind) = behind {
            behind.let_in();
        }
    }
}

impl Behind {
    pub fn new(around: &Around, root: &impl IsA<gtk::Widget>) -> Self {
        Self {
            runtime: around.runtime.clone(),
            chat: around.chat.clone(),
            chats: around.chats.clone(),
            root: root.clone().upcast(),
            since: Cell::default(),
            opener: glib::WeakRef::new(),
            from: Cell::default(),
        }
    }

    /// To call before anything in front takes the focus.
    pub fn note_opener(&self) {
        let window = self.root.root().and_downcast::<gtk::Window>();
        let opener = window.and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
        self.from.set(opener.as_ref().and_then(|opener| {
            if opener.ancestor(List::static_type()).is_some() {
                return Some(Part::Messages);
            }
            let below = self.chat.below()?;
            below.contains(opener).then_some(Part::Below)
        }));
        self.opener.set(opener.as_ref());
    }

    /// What gets the focus back instead.
    pub fn set_opener(&self, opener: &gtk::Widget) {
        self.opener.set(Some(opener));
    }

    /// Something else is in front now.
    pub fn cut_off(&self) {
        self.since.set(Some(self.runtime.now()));
        self.root.set_can_focus(false);
    }

    /// It is seen, but not to be read.
    pub fn blur(&self, blur: bool) {
        self.root.mark("blurred", blur);
    }

    /// Whether a click now is more likely one for what was there before.
    pub fn is_stray(&self) -> bool {
        let gone = self.since.get().map(|since| self.runtime.now() - since);
        // The clock may have been set back.
        gone.is_some_and(|gone| (0..STRAY).contains(&gone))
    }

    pub fn is_cut_off(&self) -> bool {
        !self.root.can_focus()
    }

    /// The keyboard gets there again.
    pub fn let_in(&self) {
        self.root.set_can_focus(true);
    }

    pub fn give_back(&self) {
        self.let_in();
        let opener = self.opener.upgrade().filter(WidgetExt::is_mapped);
        let back = opener.as_ref().is_some_and(|opener| {
            // A button in a message is out of reach once the focus left the message. Focused
            // again, it brings the user back into it.
            let was_in_reach = opener.is_focusable();
            opener.set_focusable(true);
            let back = opener.grab_focus();
            if !back {
                opener.set_focusable(was_in_reach);
            }
            back
        });
        if back {
            return;
        }
        let chat = &self.chat;
        match (self.from.get(), chat.rows()) {
            (Some(Part::Messages), Some(rows)) => rows.focus_list(),
            (Some(Part::Below), Some(_)) => chat.focus_below(),
            (Some(_), None) if self.chats.focus_beside_gone() => {}
            _ => {
                // A button that has nothing more to do is still where the user was.
                let beside = opener.as_ref().and_then(keep_focus::beside);
                if !beside.is_some_and(|beside| beside.grab_focus()) {
                    self.fall_back();
                }
            }
        }
    }

    /// The keyboard is always somewhere: where the user writes, else among the chats, else, in a
    /// window without room for those, on the button that opens them.
    fn fall_back(&self) {
        if self.chat.below().is_some() {
            self.chat.focus_below();
            return;
        }
        // They may be in the very drawer that closes.
        let chats = self.chats.scroller();
        let stay = chats.is_some_and(|chats| chats.is_ancestor(&self.root));
        if !(stay && self.chats.focus_list()) {
            self.chat.focus_first();
        }
    }
}
