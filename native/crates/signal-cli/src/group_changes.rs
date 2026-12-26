//! Says what changed in a group, rightly. signal-cli says only that it changed, and listing it
//! again gives the newest state, so:
//! - the state before is taken when the update arrives, not when it is handled, or a listing in
//!   between would hide the change;
//! - of several updates to one group queued together only the last lists and compares, against the
//!   state before the first, and names nobody if more than one person made them.

use std::collections::HashMap;
use std::fmt;

use indexmap::IndexSet;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::{ContactId, ConversationId};

struct Run {
    before: Option<Box<Conversation>>,
    pending: usize,
    actors: IndexSet<ContactId>,
}

/// What to do for one queued update.
#[derive(Clone, PartialEq, Eq)]
pub struct Turn {
    /// Not while more updates to the group are queued behind this one.
    pub last: bool,
    pub before: Option<Box<Conversation>>,
    /// The one actor of the run, or `None` when several changed things.
    pub actor: Option<ContactId>,
}

impl fmt::Debug for Turn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Turn {{ last: {} }}", self.last)
    }
}

#[derive(Default)]
pub struct GroupChangeTracker {
    runs: HashMap<ConversationId, Run>,
}

impl fmt::Debug for GroupChangeTracker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GroupChangeTracker({} runs)", self.runs.len())
    }
}

impl GroupChangeTracker {
    /// When an update is queued, with the group as it is now known.
    pub fn arrived(
        &mut self,
        chat: &ConversationId,
        current: Option<&Conversation>,
        actor: &ContactId,
    ) {
        let run = self.runs.entry(chat.clone()).or_insert_with(|| Run {
            before: current.cloned().map(Box::new),
            pending: 0,
            actors: IndexSet::new(),
        });
        run.pending += 1;
        run.actors.insert(actor.clone());
    }

    /// When a queued update is handled.
    pub fn take(&mut self, chat: &ConversationId) -> Turn {
        let Some(run) = self.runs.get_mut(chat) else {
            return Turn {
                last: true,
                before: None,
                actor: None,
            };
        };
        run.pending = run.pending.saturating_sub(1);
        let turn = Turn {
            last: run.pending == 0,
            before: run.before.clone(),
            actor: (run.actors.len() == 1)
                .then(|| run.actors.first().cloned())
                .flatten(),
        };
        if turn.last {
            self.runs.remove(chat);
        }
        turn
    }

    pub fn clear(&mut self) {
        self.runs.clear();
    }
}
