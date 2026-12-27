//! What is behind a dialog or the viewer: the keyboard does not get there until that closes.

use std::cell::Cell;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;
use snowdrop_list::List;

use crate::context::Context;
use crate::style::Mark;

/// As long as desktops allow between the two clicks of a double-click: a click that soon after
/// was not meant for what is in front.
const STRAY: Duration = Duration::from_millis(400);

pub struct Behind {
    context: Context,
    root: gtk::Widget,
    since: Cell<Option<Instant>>,
    /// What had the focus, and gets it back.
    opener: glib::WeakRef<gtk::Widget>,
    /// It was in the messages of a chat, where it may go meanwhile.
    from_chat: Cell<bool>,
}

impl Behind {
    pub fn new(context: &Context, root: &impl IsA<gtk::Widget>) -> Self {
        Self {
            context: context.clone(),
            root: root.clone().upcast(),
            since: Cell::default(),
            opener: glib::WeakRef::new(),
            from_chat: Cell::default(),
        }
    }

    /// To call before anything in front takes the focus.
    pub fn note_opener(&self) {
        let window = self.root.root().and_downcast::<gtk::Window>();
        let opener = window.and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
        let messages = opener
            .as_ref()
            .and_then(|o| o.ancestor(List::static_type()));
        self.from_chat.set(messages.is_some());
        self.opener.set(opener.as_ref());
    }

    /// Something else is in front now.
    pub fn cut_off(&self) {
        self.since.set(Some(Instant::now()));
        self.root.set_can_focus(false);
    }

    /// It is seen, but not to be read.
    pub fn blur(&self, blur: bool) {
        self.root.mark("blurred", blur);
    }

    /// Whether a click now is more likely one for what was there before.
    pub fn is_stray(&self) -> bool {
        self.since
            .get()
            .is_some_and(|since| since.elapsed() < STRAY)
    }

    pub fn give_back(&self) {
        self.root.set_can_focus(true);
        let opener = self.opener.upgrade();
        let back = opener.is_some_and(|opener| {
            if !opener.is_mapped() {
                return false;
            }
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
        let rows = self.context.chat.rows().filter(|_| self.from_chat.get());
        if let (false, Some(rows)) = (back, rows) {
            rows.focus_list();
        } else if !back {
            self.root.child_focus(gtk::DirectionType::TabForward);
        }
    }
}
