//! Edits, reactions, deletions and pins whose message is not here yet.
//!
//! It may come later: envelopes out of order, a send not yet acknowledged, or an old message that
//! history brings in hours after. Whoever stores a message applies what is held for it first.

use std::fmt;
use std::sync::Arc;

use snowdrop_domain::ids::Millis;
use snowdrop_domain::time::HOUR;
use snowdrop_domain::{Message, MessageId};

/// The oldest go first beyond this.
pub(super) const MAX: usize = 2_000;
/// A burst about one person's old messages, common right after linking, pushes out that person's
/// own and not everyone else's.
pub(super) const MAX_PER_AUTHOR: usize = 500;
/// As long as Signal Desktop waits.
pub(super) const TTL: Millis = 24 * HOUR;

/// A change to a message, made to its stored copy and to the one shown.
pub type Op = Arc<dyn Fn(&mut Message) + Send + Sync>;

#[derive(Clone)]
struct Held {
    id: MessageId,
    op: Op,
    at: Millis,
}

pub struct HeldOps {
    /// Oldest first.
    held: Vec<Held>,
    max: usize,
    max_per_author: usize,
}

impl fmt::Debug for HeldOps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HeldOps({})", self.held.len())
    }
}

impl Default for HeldOps {
    fn default() -> Self {
        Self {
            held: Vec::new(),
            max: MAX,
            max_per_author: MAX_PER_AUTHOR,
        }
    }
}

/// What [`HeldOps::apply`] used up, to give back if storing the messages fails.
#[must_use]
pub struct Applied(Vec<Held>);

impl fmt::Debug for Applied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Applied({})", self.0.len())
    }
}

fn author(id: &MessageId) -> &str {
    let id = id.as_str();
    id.rsplit_once(':').map_or(id, |(author, _)| author)
}

impl HeldOps {
    pub fn hold(&mut self, id: MessageId, op: Op, now: Millis) {
        self.prune(now);
        let same_author = |held: &Held| author(&held.id) == author(&id);
        if self.held.iter().filter(|h| same_author(h)).count() >= self.max_per_author
            && let Some(oldest) = self.held.iter().position(same_author)
        {
            self.held.remove(oldest);
        }
        self.held.push(Held { id, op, at: now });
        self.trim();
    }

    /// What came for `id`, in the order it came, and lets go of it.
    pub fn take(&mut self, id: &MessageId, now: Millis) -> Vec<Op> {
        self.prune(now);
        let mine = self.held.extract_if(.., |held| held.id == *id);
        mine.map(|held| held.op).collect()
    }

    /// Applies what is held for these messages, oldest first, and lets go of it.
    pub fn apply(&mut self, messages: &mut [Message], now: Millis) -> Applied {
        self.prune(now);
        if self.held.is_empty() {
            return Applied(Vec::new());
        }
        let mut used = Vec::new();
        self.held.retain(|held| {
            let mut found = false;
            for message in messages.iter_mut().filter(|m| m.id == held.id) {
                (held.op)(message);
                found = true;
            }
            if found {
                used.push(held.clone());
            }
            !found
        });
        Applied(used)
    }

    /// Takes back what was applied to messages that could not be stored, as old as it was.
    pub fn restore(&mut self, applied: Applied) {
        let newer = std::mem::replace(&mut self.held, applied.0);
        self.held.extend(newer);
        self.held.sort_by_key(|held| held.at);
        self.trim();
    }

    fn trim(&mut self) {
        let excess = self.held.len().saturating_sub(self.max);
        self.held.drain(..excess);
    }

    fn prune(&mut self, now: Millis) {
        self.held.retain(|held| now - held.at <= TTL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::message;

    fn id(author: &str, sent_at: Millis) -> MessageId {
        MessageId::new(&author.into(), sent_at)
    }

    fn write(tag: &'static str) -> Op {
        Arc::new(move |m| m.body.push_str(tag))
    }

    /// What is held for `id`, told by what it writes.
    fn taken(ops: &mut HeldOps, author: &str, sent_at: Millis, now: Millis) -> String {
        let mut messages = [message(author, sent_at)];
        let _ = ops.apply(&mut messages, now);
        messages[0].body.clone()
    }

    #[test]
    fn the_oldest_go_first_beyond_the_limit() {
        let mut ops = HeldOps {
            max: 3,
            ..HeldOps::default()
        };
        for i in 1..=4 {
            ops.hold(id(&format!("a{i}"), i), write("x"), i);
        }
        assert_eq!(ops.held.len(), 3);
        assert_eq!(taken(&mut ops, "a1", 1, 5), "");
        assert_eq!(taken(&mut ops, "a4", 4, 5), "x");
    }

    #[test]
    fn a_burst_about_one_author_leaves_the_others_alone() {
        let mut ops = HeldOps {
            max: 6,
            max_per_author: 3,
            ..HeldOps::default()
        };
        ops.hold(id("genuine", 1), write("y"), 1);
        for i in 0..10 {
            ops.hold(id("flood", 100 + i), write("x"), 2 + i);
        }
        assert_eq!(taken(&mut ops, "genuine", 1, 20), "y");
        assert_eq!(ops.held.len(), 3);
        assert_eq!(taken(&mut ops, "flood", 100, 20), "");
        assert_eq!(taken(&mut ops, "flood", 109, 20), "x");
    }

    #[test]
    fn ops_are_applied_once_in_order_and_can_be_given_back() {
        let mut ops = HeldOps::default();
        ops.hold(id("a", 1), write("1"), 0);
        ops.hold(id("a", 1), write("2"), 1);
        let mut messages = [message("a", 1), message("a", 2)];
        let applied = ops.apply(&mut messages, 2);
        assert_eq!([&*messages[0].body, &*messages[1].body], ["12", ""]);
        assert!(ops.held.is_empty());
        ops.hold(id("a", 1), write("3"), 2);
        ops.restore(applied);
        assert_eq!(taken(&mut ops, "a", 1, 3), "123");
    }

    #[test]
    fn an_op_is_given_up_after_a_day() {
        let mut ops = HeldOps::default();
        ops.hold(id("a", 1), write("x"), 0);
        ops.hold(id("b", 1), write("x"), 1);
        assert_eq!(taken(&mut ops, "a", 1, TTL + 1), "");
        assert_eq!(taken(&mut ops, "b", 1, TTL + 1), "x");
    }
}
