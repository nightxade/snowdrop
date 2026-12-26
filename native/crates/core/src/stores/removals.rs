//! Ids of messages deleted or expired, whether or not a window held them: for readers of messages
//! that are not in memory, such as the search over all chats.

use std::fmt;

use indexmap::IndexSet;
use snowdrop_domain::MessageId;

/// How many are remembered, the oldest forgotten first.
pub const REMOVALS_CAP: usize = 1000;

#[derive(Default)]
pub struct Removals {
    ids: IndexSet<MessageId>,
}

impl fmt::Debug for Removals {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Removals").finish_non_exhaustive()
    }
}

impl Removals {
    pub fn contains(&self, id: &MessageId) -> bool {
        self.ids.contains(id)
    }

    /// Oldest first.
    pub fn ids(&self) -> impl Iterator<Item = &MessageId> {
        self.ids.iter()
    }

    pub fn note(&mut self, ids: &[MessageId]) {
        for id in ids {
            self.ids.insert(id.clone());
        }
        let excess = self.ids.len().saturating_sub(REMOVALS_CAP);
        self.ids.drain(..excess);
    }
}
