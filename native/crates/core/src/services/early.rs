//! What came before the message it is about. Those who store messages share it: the inbox and
//! the send pipeline.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use snowdrop_domain::{ContactId, MessageId};

use super::held_ops::HeldOps;
use super::held_receipts::HeldReceipts;

#[derive(Debug, Default)]
pub struct Early {
    pub ops: RefCell<HeldOps>,
    pub receipts: RefCell<HeldReceipts>,
    pub taken_back: TakenBack,
}

type Watched = Rc<RefCell<HashMap<MessageId, HashSet<ContactId>>>>;

/// Reactions taken back while a send of ours settles. Its row and its stored copy are merged then,
/// and a reaction that only one of the two still has must not come back.
#[derive(Debug, Default)]
pub struct TakenBack(Watched);

impl TakenBack {
    /// Notes who takes their reaction to `message` back, until the watch is dropped.
    pub fn watch(&self, message: &MessageId) -> Watch {
        self.0.borrow_mut().insert(message.clone(), HashSet::new());
        Watch {
            all: Rc::clone(&self.0),
            message: message.clone(),
        }
    }

    pub(super) fn note(&self, message: &MessageId, who: &ContactId) {
        if let Some(watched) = self.0.borrow_mut().get_mut(message) {
            watched.insert(who.clone());
        }
    }
}

#[derive(Debug)]
pub struct Watch {
    all: Watched,
    message: MessageId,
}

impl Watch {
    pub fn has(&self, who: &ContactId) -> bool {
        let all = self.all.borrow();
        all.get(&self.message).is_some_and(|w| w.contains(who))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.all.borrow_mut().remove(&self.message);
    }
}
