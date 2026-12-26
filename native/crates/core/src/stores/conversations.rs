//! What the backend says about each chat, and how far the user has read it.
//!
//! Read cursors and unread counts go by `seq`, the order of arrival, never by a sender's clock: a
//! wrong clock must still give a badge. What the user arranges is in [`super::local`], so that a
//! backend update cannot overwrite it.

use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use snowdrop_domain::conversation::{Conversation, MuteState};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::mentions::mentions_contact;
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId, Seq};

/// Removals remembered per chat, so that one seen twice comes off the badge once.
const REMOVED_KEPT: usize = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unread {
    pub count: u32,
    pub mentions: u32,
}

impl Unread {
    /// With nothing to count there are no mentions either.
    fn normalised(self) -> Self {
        if self.count == 0 {
            Self::default()
        } else {
            self
        }
    }

    fn minus(self, read: Self) -> Self {
        Self {
            count: self.count.saturating_sub(read.count),
            mentions: self.mentions.saturating_sub(read.mentions),
        }
    }
}

/// Someone else's real message that arrived after the cursor.
pub fn counts_as_unread(message: &Message, self_id: &ContactId, cursor: Option<Seq>) -> bool {
    message.author_id != *self_id
        && message.kind == MessageKind::Normal
        && !message.deleted
        && message
            .seq
            .is_some_and(|seq| cursor.is_none_or(|c| seq > c))
}

pub fn compute_unread<'a>(
    messages: impl IntoIterator<Item = &'a Message>,
    self_id: &ContactId,
    cursor: Option<Seq>,
) -> Unread {
    let mut unread = Unread::default();
    for message in messages {
        if counts_as_unread(message, self_id, cursor) {
            unread.count += 1;
            unread.mentions += u32::from(mentions_contact(&message.ranges, self_id));
        }
    }
    unread
}

pub fn is_muted(muted: MuteState, now: Millis) -> bool {
    match muted {
        MuteState::Unmuted => false,
        MuteState::Forever => true,
        MuteState::Until(until) => until > now,
    }
}

#[derive(Default)]
pub struct Conversations {
    by_id: IndexMap<ConversationId, Rc<Conversation>>,
    read_cursors: HashMap<ConversationId, Seq>,
    unread: HashMap<ConversationId, Unread>,
    /// The newest known message of each, for the sidebar.
    last_message: HashMap<ConversationId, Rc<Message>>,
    /// The messages counted into each badge, so that one applied twice counts once.
    counted: HashMap<ConversationId, HashMap<MessageId, Seq>>,
    /// Removals already taken off a badge. A message counted in an earlier run is not in
    /// `counted`, so its first removal is the one that counts.
    removed: HashMap<ConversationId, IndexSet<MessageId>>,
}

impl fmt::Debug for Conversations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Conversations").finish_non_exhaustive()
    }
}

impl Conversations {
    pub fn get(&self, chat: &ConversationId) -> Option<&Rc<Conversation>> {
        self.by_id.get(chat)
    }

    /// Every chat, in the order first seen.
    pub fn all(&self) -> impl Iterator<Item = &Rc<Conversation>> + Clone {
        self.by_id.values()
    }

    pub fn unread(&self, chat: &ConversationId) -> Unread {
        self.unread.get(chat).copied().unwrap_or_default()
    }

    /// The `seq` of the last message the user has read.
    pub fn read_cursor(&self, chat: &ConversationId) -> Option<Seq> {
        self.read_cursors.get(chat).copied()
    }

    pub fn last_message(&self, chat: &ConversationId) -> Option<&Rc<Message>> {
        self.last_message.get(chat)
    }

    /// Takes what the backend says, keeping the newest activity time.
    pub fn upsert_many(&mut self, conversations: impl IntoIterator<Item = Conversation>) {
        for mut next in conversations {
            if let Some(held) = self.by_id.get(&next.id) {
                next.last_activity_at = next.last_activity_at.max(held.last_activity_at);
                if **held == next {
                    continue;
                }
            }
            self.by_id.insert(next.id.clone(), Rc::new(next));
        }
    }

    pub fn upsert(&mut self, conversation: Conversation) {
        self.upsert_many([conversation]);
    }

    /// Removes chats the user deleted, with everything counted for them.
    pub fn remove_many(&mut self, chats: &[ConversationId]) {
        self.drop_placeholders(chats);
        for chat in chats {
            self.counted.remove(chat);
            self.removed.remove(chat);
            self.unread.remove(chat);
            self.read_cursors.remove(chat);
        }
    }

    /// Drops empty rows that turned out not to belong yet. The unread count and cursor stay with
    /// the id, for the real chat that appears under it when a message arrives.
    pub fn drop_placeholders(&mut self, chats: &[ConversationId]) {
        for chat in chats {
            self.by_id.shift_remove(chat);
            self.last_message.remove(chat);
        }
    }

    /// Moves the last activity forward, never back: a late event must not reorder the list.
    pub fn bump_activity(&mut self, chat: &ConversationId, at: Millis) {
        if let Some(held) = self.by_id.get_mut(chat)
            && held.last_activity_at < at
        {
            Rc::make_mut(held).last_activity_at = at;
        }
    }

    pub fn set_read_cursors(&mut self, cursors: impl IntoIterator<Item = (ConversationId, Seq)>) {
        self.read_cursors.extend(cursors);
    }

    pub fn set_unread(&mut self, chat: &ConversationId, unread: Unread) {
        if self.unread(chat) != unread {
            self.unread.insert(chat.clone(), unread.normalised());
        }
    }

    /// Counts a newly stored message if it is unread.
    pub fn apply_incoming(&mut self, message: &Message, self_id: &ContactId) {
        let chat = &message.conversation_id;
        if !counts_as_unread(message, self_id, self.read_cursor(chat)) {
            return;
        }
        let Some(seq) = message.seq else { return };
        let counted = self.counted.entry(chat.clone()).or_default();
        if counted.contains_key(&message.id) {
            return;
        }
        counted.insert(message.id.clone(), seq);
        if let Some(removed) = self.removed.get_mut(chat) {
            removed.shift_remove(&message.id);
        }
        let mut unread = self.unread(chat);
        unread.count += 1;
        unread.mentions += u32::from(mentions_contact(&message.ranges, self_id));
        self.set_unread(chat, unread);
    }

    /// Takes off a message that stopped counting (it was deleted), if it was unread.
    pub fn apply_removal(&mut self, message: &Message, self_id: &ContactId) {
        let chat = &message.conversation_id;
        if !counts_as_unread(message, self_id, self.read_cursor(chat)) {
            return;
        }
        let removed = self.removed.entry(chat.clone()).or_default();
        if !removed.insert(message.id.clone()) {
            return;
        }
        if removed.len() > REMOVED_KEPT {
            removed.shift_remove_index(0);
        }
        if let Some(counted) = self.counted.get_mut(chat) {
            counted.remove(&message.id);
        }
        let mentions = u32::from(mentions_contact(&message.ranges, self_id));
        let unread = self.unread(chat).minus(Unread { count: 1, mentions });
        self.set_unread(chat, unread);
    }

    /// Moves the read cursor to `up_to` and clears the badge; answers whether anything changed.
    /// With `read` (what was counted from the messages up to `up_to`) only that much comes off,
    /// so that what was counted since stays unread.
    pub fn mark_read(&mut self, chat: &ConversationId, up_to: Seq, read: Option<Unread>) -> bool {
        let cursor = self.read_cursor(chat);
        let current = self.unread(chat);
        if cursor.is_some_and(|c| c >= up_to) && current.count == 0 {
            return false;
        }
        let up_to = cursor.map_or(up_to, |c| c.max(up_to));
        if let Some(counted) = self.counted.get_mut(chat) {
            counted.retain(|_, seq| *seq > up_to);
        }
        let left = read.map_or_else(Unread::default, |read| current.minus(read));
        self.read_cursors.insert(chat.clone(), up_to);
        self.unread.insert(chat.clone(), left.normalised());
        true
    }

    /// Takes `message` as the preview if it is newer than the one there, or is that message in a
    /// newer state.
    pub fn note_latest(&mut self, message: Rc<Message>) {
        if message.previewless {
            return;
        }
        let place = |m: &Message| (m.seq.is_none(), m.seq);
        let takes = self
            .last_message
            .get(&message.conversation_id)
            .is_none_or(|held| {
                held.id == message.id
                    || (held.nonce.is_some() && held.nonce == message.nonce)
                    // Two that are not stored yet are neither newer.
                    || place(&message) > place(held)
            });
        if takes {
            self.last_message
                .insert(message.conversation_id.clone(), message);
        }
    }

    /// The message `removed` left the chat: if it is the preview, `next` (the newest that
    /// remains) takes its place. Unlike [`Self::note_latest`] this can go back.
    pub fn replace_latest(
        &mut self,
        chat: &ConversationId,
        removed: &MessageId,
        next: Option<Rc<Message>>,
    ) {
        if self.last_message.get(chat).is_none_or(|m| m.id != *removed) {
            return;
        }
        match next {
            Some(next) => self.last_message.insert(chat.clone(), next),
            None => self.last_message.remove(chat),
        };
    }
}
