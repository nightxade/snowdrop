//! While messages from before this connection still arrive, the list and its badges keep still
//! (S1). A new chat shows all the same, and so does whatever the user does here.

use std::collections::{HashMap, HashSet};

use snowdrop_core::stores::conversations::Unread;
use snowdrop_core::stores::views::{Organisation, Row, TitleOrder, conversation_rows};
use snowdrop_domain::ConversationId;

use crate::look::Look;

#[derive(Default)]
pub(crate) struct Hold(Option<Held>);

/// How it was when the messages began to arrive.
struct Held {
    rows: Vec<Row>,
    unread: HashMap<ConversationId, Unread>,
    /// The chats that came since, as they came.
    later: HashMap<ConversationId, Unread>,
}

impl Hold {
    /// Must hear of every change before the next one.
    pub fn follow(&mut self, look: &Look<'_>, order: &TitleOrder) {
        if !look.session.is_catching_up() {
            self.0 = None;
            return;
        }
        let chats = look.conversations.all().map(|chat| &chat.id);
        let now = chats.map(|chat| (chat, look.conversations.unread(chat)));
        if let Some(held) = &mut self.0 {
            for (chat, unread) in now {
                if !held.unread.contains_key(chat) {
                    held.later.entry(chat.clone()).or_insert(unread);
                }
            }
            return;
        }
        let unread: HashMap<_, _> = now.map(|(chat, unread)| (chat.clone(), unread)).collect();
        // An empty list, or one not counted yet, is not worth keeping.
        if look.session.phase().is_synced() && !unread.is_empty() {
            self.0 = Some(Held {
                rows: rows(look, order),
                unread,
                later: HashMap::new(),
            });
        }
    }

    /// The chats in the order the list has them.
    pub fn rows(&self, look: &Look<'_>, order: &TitleOrder) -> Vec<Row> {
        let live = rows(look, order);
        let Some(held) = &self.0 else { return live };
        let known: HashSet<&ConversationId> = held.rows.iter().map(id).collect();
        let (old, mut shown): (Vec<_>, Vec<_>) =
            live.into_iter().partition(|row| known.contains(id(row)));
        let mut old: HashMap<ConversationId, Row> =
            old.into_iter().map(|row| (id(&row).clone(), row)).collect();
        shown.extend(held.rows.iter().filter_map(|before| {
            let now = old.remove(id(before))?;
            Some(with_own_choices(before, now))
        }));
        shown
    }

    /// What the row of a chat shows as unread.
    pub fn unread(&self, look: &Look<'_>, chat: &ConversationId) -> Unread {
        self.held(look, chat, |held| held.later.get(chat).copied())
    }

    /// What a chat adds to the marks of its section and its tile. A new one adds nothing yet.
    pub fn counted(&self, look: &Look<'_>, chat: &ConversationId) -> Unread {
        self.held(look, chat, |_| None)
    }

    fn held(
        &self,
        look: &Look<'_>,
        chat: &ConversationId,
        or: impl Fn(&Held) -> Option<Unread>,
    ) -> Unread {
        match &self.0 {
            None => look.conversations.unread(chat),
            // What the user marked read is read, and stays so until the end.
            Some(_) if look.session.held_released().contains(chat) => Unread::default(),
            Some(held) => held
                .unread
                .get(chat)
                .copied()
                .or_else(|| or(held))
                .unwrap_or_default(),
        }
    }
}

fn id(row: &Row) -> &ConversationId {
    &row.conversation.id
}

fn rows(look: &Look<'_>, order: &TitleOrder) -> Vec<Row> {
    conversation_rows(&look.conversations, look.local.conversations(), order)
}

/// Pinning, archiving and muting apply at once. A chat that left the archive because something
/// came in is an arrival like any other, and stays there until the end.
fn with_own_choices(before: &Row, now: Row) -> Row {
    let came_back = before.local.archived
        && !now.local.archived
        && !now.local.pinned
        && now.conversation.last_activity_at != before.conversation.last_activity_at;
    let archived = came_back || now.local.archived;
    let local = Organisation {
        archived,
        ..now.local
    };
    Row { local, ..now }
}

impl std::fmt::Debug for Hold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Hold").field(&self.0.is_some()).finish()
    }
}
