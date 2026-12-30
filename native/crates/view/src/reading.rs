//! What the reader has seen of an open chat, and what that means for it.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::Subscription;
use snowdrop_core::stores::conversations::Unread;
use snowdrop_domain::ConversationId;

use crate::timeline::{Line, Shows};

/// With the new messages this close to the end they are all on screen from there.
const NEAR_END: usize = 12;

/// So many rows from the last one loaded, the next page is asked for, for it to be there in time.
const ROWS_AHEAD: usize = 24;

/// Where a chat opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opening {
    End,
    /// At the row where the new messages begin.
    New(String),
}

impl Opening {
    pub fn of(lines: &[Line]) -> Self {
        let new = lines.iter().position(|line| line.shows == Shows::New);
        match new {
            Some(at) if lines.len() - at > NEAR_END => Self::New(lines[at].key.clone()),
            _ => Self::End,
        }
    }
}

/// Whether the pages before and after are wanted, with these rows on screen out of `count`.
pub fn pages_wanted(first: usize, last: usize, count: usize) -> (bool, bool) {
    (first <= ROWS_AHEAD, last + 1 + ROWS_AHEAD >= count)
}

/// How far the reader is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Position {
    /// At the end of the newest messages, or on the way there: taken along to what arrives.
    pub follows: bool,
    /// The end of the newest one is on screen.
    pub at_end: bool,
    /// More than a view away from the end of what is loaded.
    pub far: bool,
    /// Where the row is with which the new messages begin, if it is loaded.
    pub divider: Option<Divider>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Divider {
    Above,
    Visible,
    Below,
}

/// Whether the user just began to send a message: it is always shown, wherever the reader is.
pub fn began_to_send(before: &[Line], now: &[Line]) -> bool {
    let last = now.last();
    let is_pending =
        matches!(last.map(|line| &line.shows), Some(Shows::Message { id, .. }) if id.is_pending());
    is_pending && !before.is_empty() && before.last().map(|b| &b.key) != last.map(|n| &n.key)
}

/// Marks an open chat as read while its newest message is on screen and the user looks. Dropping
/// it says that nobody reads any more.
pub struct Reading {
    inner: Rc<Inner>,
    _watching: [Subscription; 3],
}

impl fmt::Debug for Reading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reading").finish_non_exhaustive()
    }
}

struct Inner {
    app: Rc<Snowdrop>,
    chat: ConversationId,
    position: Cell<Position>,
    /// As it was when it was last looked at: reading takes a while, and is started once.
    seen: Cell<Seen>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Seen {
    looks: bool,
    has_news: bool,
}

impl Reading {
    pub fn new(app: &Rc<Snowdrop>, chat: ConversationId) -> Self {
        let inner = Rc::new(Inner {
            app: Rc::clone(app),
            chat,
            position: Cell::default(),
            seen: Cell::default(),
        });
        let look = || {
            let inner = Rc::downgrade(&inner);
            move || {
                if let Some(inner) = inner.upgrade() {
                    inner.look();
                }
            }
        };
        let stores = &app.stores;
        let watching = [
            stores.ui.subscribe(look()),
            stores.conversations.subscribe(look()),
            stores.local.subscribe(look()),
        ];
        let reading = Self {
            inner,
            _watching: watching,
        };
        reading.inner.publish();
        reading
    }

    pub fn moved_to(&self, position: Position) {
        if self.inner.position.replace(position) != position {
            self.inner.publish();
            self.inner.look();
        }
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        let Inner { app, chat, .. } = &*self.inner;
        app.stores.ui.update(|ui| ui.set_scrolled_up(chat, false));
    }
}

impl Inner {
    /// What arrives while the reader is elsewhere in the chat stays unread.
    fn publish(&self) {
        let up = !self.position.get().follows;
        let ui = &self.app.stores.ui;
        ui.update(|ui| ui.set_scrolled_up(&self.chat, up));
    }

    fn look(&self) {
        let now = self.now();
        if self.seen.replace(now) == now || !(now.looks && now.has_news) {
            return;
        }
        let (reads, chat) = (self.app.sync.reads().clone(), self.chat.clone());
        let read = async move {
            if let Err(error) = reads.mark_read(&chat).await {
                log::error!("marking a chat as read failed: {error}");
            }
        };
        self.app.app().runtime.spawn(read).detach();
    }

    fn now(&self) -> Seen {
        let stores = &self.app.stores;
        let (ui, local) = (stores.ui.get(), stores.local.get());
        let Position {
            follows, at_end, ..
        } = self.position.get();
        // A mark the user made stays until they do something in the chat.
        let is_marked = local
            .conversation(&self.chat)
            .is_some_and(|c| c.marked_unread);
        Seen {
            looks: follows && at_end && ui.window_focused() && !ui.chat_covered() && !is_marked,
            has_news: stores.conversations.get().unread(&self.chat) != Unread::default()
                || local.has_unread_activity(&self.chat),
        }
    }
}
