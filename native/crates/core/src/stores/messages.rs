//! The part of each open chat's history that is in memory.
//!
//! A window is a stretch of the timeline without gaps, ordered by `seq`. It reaches the newest
//! message, so that new ones join it, or it does not: the reader jumped back. It is capped, and
//! loses messages from the side the reader is moving away from.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use snowdrop_domain::message::Attachment;
use snowdrop_domain::{ConversationId, Message, MessageId};

use super::removals::Removals;

/// Most messages kept per window.
pub const WINDOW_CAP: usize = 400;

/// How many removed ids are remembered, so a reply bar learns that its message is gone.
const GONE_CAP: usize = 500;

/// Messages are shared, so a row can tell that its own did not change by the pointer.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts, not states"
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    /// Oldest first.
    messages: Vec<Rc<Message>>,
    pub has_more_before: bool,
    pub has_more_after: bool,
    /// It ends at the newest message.
    pub at_present: bool,
    pub loading: bool,
    /// A page has been loaded.
    pub loaded: bool,
}

impl Default for Window {
    /// A chat never opened.
    fn default() -> Self {
        Self {
            messages: Vec::new(),
            has_more_before: true,
            has_more_after: false,
            at_present: true,
            loading: false,
            loaded: false,
        }
    }
}

#[derive(Clone, Copy)]
enum Side {
    Oldest,
    Newest,
}

/// A message without a `seq` is newer than any with one.
fn timeline_order(a: &Rc<Message>, b: &Rc<Message>) -> Ordering {
    let place = |m: &Message| (m.seq.is_none(), m.seq);
    place(a).cmp(&place(b)).then_with(|| a.id.cmp(&b.id))
}

impl Window {
    pub fn messages(&self) -> &[Rc<Message>] {
        &self.messages
    }

    pub fn message(&self, id: &MessageId) -> Option<&Rc<Message>> {
        self.position(id).map(|at| &self.messages[at])
    }

    /// The newest message that `accept` takes, for "↑ to edit".
    pub fn newest_where(&self, accept: impl Fn(&Message) -> bool) -> Option<&Rc<Message>> {
        self.messages.iter().rev().find(|m| accept(m))
    }

    fn position(&self, id: &MessageId) -> Option<usize> {
        // What changes is nearly always near the end.
        self.messages.iter().rposition(|m| m.id == *id)
    }

    fn merge(&mut self, messages: impl IntoIterator<Item = Message>) {
        for message in messages {
            let message = Rc::new(message);
            match self.position(&message.id) {
                Some(at) => self.messages[at] = message,
                None => self.messages.push(message),
            }
        }
        self.messages.sort_by(timeline_order);
    }

    fn evict(&mut self, cap: usize, side: Side) {
        let excess = self.messages.len().saturating_sub(cap);
        if excess == 0 {
            return;
        }
        match side {
            Side::Oldest => {
                self.messages.drain(..excess);
                self.has_more_before = true;
            }
            Side::Newest => {
                self.messages.truncate(cap);
                self.has_more_after = true;
                self.at_present = false;
            }
        }
    }
}

#[derive(Debug)]
pub struct Messages {
    windows: HashMap<ConversationId, Window>,
    /// Ids of messages deleted or expired, not merely let go of; oldest first.
    gone: Vec<MessageId>,
    removals: Removals,
    cap: usize,
}

impl Default for Messages {
    fn default() -> Self {
        Self::with_cap(WINDOW_CAP)
    }
}

impl Messages {
    pub fn with_cap(cap: usize) -> Self {
        Self {
            windows: HashMap::new(),
            gone: Vec::new(),
            removals: Removals::default(),
            cap,
        }
    }

    pub fn window(&self, chat: &ConversationId) -> Option<&Window> {
        self.windows.get(chat)
    }

    pub fn message(&self, chat: &ConversationId, id: &MessageId) -> Option<&Rc<Message>> {
        self.window(chat)?.message(id)
    }

    pub fn find_by_nonce(&self, chat: &ConversationId, nonce: &str) -> Option<&Rc<Message>> {
        self.window(chat)?
            .newest_where(|m| m.nonce.as_deref() == Some(nonce))
    }

    /// Messages removed for good, oldest removal first. Bounded.
    pub fn gone(&self) -> &[MessageId] {
        &self.gone
    }

    /// The same, also of chats with no window.
    pub const fn removals(&self) -> &Removals {
        &self.removals
    }

    /// Opens a window at a place: the chat's end, or a message jumped to.
    pub fn replace_window(
        &mut self,
        chat: &ConversationId,
        messages: Vec<Message>,
        has_more_before: bool,
        has_more_after: bool,
    ) {
        let mut window = Window {
            has_more_before,
            has_more_after,
            at_present: !has_more_after,
            loaded: true,
            ..Window::default()
        };
        window.merge(messages);
        self.windows.insert(chat.clone(), window);
    }

    /// Adds an older page.
    pub fn prepend_page(
        &mut self,
        chat: &ConversationId,
        messages: Vec<Message>,
        has_more_before: bool,
    ) {
        let cap = self.cap;
        let window = self.windows.entry(chat.clone()).or_default();
        window.merge(messages);
        window.has_more_before = has_more_before;
        window.loading = false;
        window.evict(cap, Side::Newest);
    }

    /// Adds a newer page.
    pub fn append_page(
        &mut self,
        chat: &ConversationId,
        messages: Vec<Message>,
        has_more_after: bool,
    ) {
        let cap = self.cap;
        let window = self.windows.entry(chat.clone()).or_default();
        window.merge(messages);
        window.has_more_after = has_more_after;
        window.at_present = !has_more_after;
        window.loading = false;
        window.evict(cap, Side::Oldest);
    }

    pub fn set_loading(&mut self, chat: &ConversationId, loading: bool) {
        if loading {
            self.windows.entry(chat.clone()).or_default().loading = true;
        } else if let Some(window) = self.windows.get_mut(chat).filter(|w| w.loading) {
            window.loading = false;
            // The chat was closed while it loaded: leave nothing behind.
            if !window.loaded && window.messages.is_empty() {
                self.windows.remove(chat);
            }
        }
    }

    /// Takes a message that just arrived or was just sent: into a window that shows the present,
    /// or in place of the copy any window has. Answers whether it is in memory now.
    pub fn append_live(&mut self, message: Message) -> bool {
        let Some(window) = self.windows.get_mut(&message.conversation_id) else {
            return false;
        };
        if window.position(&message.id).is_some() {
            window.merge([message]);
            return true;
        }
        if !window.loaded || !window.at_present {
            return false;
        }
        window.merge([message]);
        window.evict(self.cap, Side::Oldest);
        true
    }

    /// Changes a message if it is in memory.
    pub fn update(
        &mut self,
        chat: &ConversationId,
        id: &MessageId,
        change: impl FnOnce(&mut Message),
    ) {
        let Some(window) = self.windows.get_mut(chat) else {
            return;
        };
        let Some(current) = window.message(id) else {
            return;
        };
        let mut next = Message::clone(current);
        change(&mut next);
        if next != **current {
            window.merge([next]);
        }
    }

    /// The kept originals of these attachments were removed.
    pub fn forget_originals(&mut self, attachments: &HashSet<&str>) {
        let windows = self.windows.values_mut();
        for message in windows.flat_map(|w| &mut w.messages) {
            let gone = |a: &Attachment| a.original && attachments.contains(a.id.as_str());
            if message.attachments.iter().any(gone) {
                let own = Rc::make_mut(message).attachments.iter_mut();
                own.filter(|a| gone(a)).for_each(|a| a.original = false);
            }
        }
    }

    /// Takes out messages that were deleted or expired.
    pub fn remove(&mut self, chat: &ConversationId, ids: &[MessageId]) {
        self.removals.note(ids);
        let Some(window) = self.windows.get_mut(chat) else {
            return;
        };
        window.messages.retain(|m| !ids.contains(&m.id));
        self.gone.retain(|id| !ids.contains(id));
        for id in ids {
            if !self.gone.contains(id) {
                self.gone.push(id.clone());
            }
        }
        let excess = self.gone.len().saturating_sub(GONE_CAP);
        self.gone.drain(..excess);
    }

    /// Lets go of a chat's window, at any time: a missing window reads as one never opened.
    pub fn close_window(&mut self, chat: &ConversationId) {
        self.windows.remove(chat);
    }

    /// Puts the acknowledged message where the pending one with this nonce was. The copy that came
    /// back from another device may already be there: the two become one.
    pub fn reconcile(&mut self, chat: &ConversationId, nonce: &str, mut sent: Message) {
        let Some(window) = self.windows.get_mut(chat) else {
            return;
        };
        sent.nonce = Some(nonce.to_owned());
        let pending = window
            .newest_where(|m| m.nonce.as_deref() == Some(nonce))
            .map(|m| m.id.clone());
        let echo = window.message(&sent.id);
        if let Some(echo) = echo {
            sent.fill_from(echo);
        }
        let shown = pending.is_some() || echo.is_some();
        if let Some(pending) = pending.filter(|id| *id != sent.id) {
            window.messages.retain(|m| m.id != pending);
        }
        if shown || (window.loaded && window.at_present) {
            window.merge([sent]);
        }
    }
}
