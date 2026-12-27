//! Lets only so many do a thing at once. The others wait for their turn.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use futures_channel::oneshot;

/// Who goes next when a place is free.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Who has waited longest.
    First,
    /// Who came last, for what is wanted now is what was asked for last.
    Last,
}

#[derive(Debug)]
pub struct Turns {
    places: usize,
    next: Next,
    taken: Cell<usize>,
    waiting: RefCell<VecDeque<oneshot::Sender<Turn>>>,
}

/// A place, until it is dropped.
#[must_use = "dropping it lets the next one go"]
#[derive(Debug)]
pub struct Turn(Rc<Turns>);

impl Turns {
    pub fn new(places: usize, next: Next) -> Rc<Self> {
        Rc::new(Self {
            places,
            next,
            taken: Cell::new(0),
            waiting: RefCell::default(),
        })
    }

    fn give(self: &Rc<Self>) -> Turn {
        self.taken.set(self.taken.get() + 1);
        Turn(Rc::clone(self))
    }

    /// Waits for a place. `None` if everyone was sent away.
    pub async fn take(self: &Rc<Self>) -> Option<Turn> {
        if self.taken.get() < self.places {
            return Some(self.give());
        }
        let (give, wait) = oneshot::channel();
        self.waiting.borrow_mut().push_back(give);
        wait.await.ok()
    }

    /// Nobody who waits now gets a turn.
    pub fn send_away(&self) {
        // Outside of the borrow: whoever waited may ask again at once.
        drop(self.waiting.take());
    }

    fn pop(&self) -> Option<oneshot::Sender<Turn>> {
        let mut waiting = self.waiting.borrow_mut();
        match self.next {
            Next::First => waiting.pop_front(),
            Next::Last => waiting.pop_back(),
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let turns = &self.0;
        turns.taken.set(turns.taken.get() - 1);
        while let Some(next) = turns.pop() {
            if !next.is_canceled() {
                // If it is refused after all, it is dropped here and the one after gets it.
                drop(next.send(turns.give()));
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;

    /// The turn, if it is given by now.
    fn now(wait: &mut (impl Future<Output = Option<Turn>> + Unpin)) -> Option<Turn> {
        wait.now_or_never().flatten()
    }

    #[test]
    fn as_many_go_as_there_are_places_and_the_others_in_order() {
        for (next, order) in [(Next::First, [0, 1]), (Next::Last, [1, 0])] {
            let turns = Turns::new(2, next);
            let first = turns.take().now_or_never().flatten().expect("a place");
            let second = turns.take().now_or_never().flatten().expect("a place");
            let mut waiting = [Box::pin(turns.take()), Box::pin(turns.take())];
            assert!(waiting.iter_mut().all(|w| now(w).is_none()));
            drop(first);
            let third = now(&mut waiting[order[0]]).expect("its turn");
            assert!(now(&mut waiting[order[1]]).is_none());
            drop((second, third));
            assert!(now(&mut waiting[order[1]]).is_some());
        }
    }

    #[test]
    fn who_no_longer_waits_is_passed_over() {
        let turns = Turns::new(1, Next::First);
        let held = turns.take().now_or_never().flatten().expect("a place");
        let mut gone = Box::pin(turns.take());
        let mut late = Box::pin(turns.take());
        assert!(now(&mut gone).is_none() && now(&mut late).is_none());
        drop(gone);
        drop(held);
        assert!(now(&mut late).is_some());
        // Its place is free again.
        assert!(turns.take().now_or_never().flatten().is_some());
    }

    #[test]
    fn who_is_sent_away_gets_none() {
        let turns = Turns::new(1, Next::First);
        let held = turns.take().now_or_never().flatten();
        let mut waiting = Box::pin(turns.take());
        assert!(now(&mut waiting).is_none());
        turns.send_away();
        assert_eq!(
            waiting.now_or_never().map(|turn| turn.is_none()),
            Some(true)
        );
        drop(held);
        assert!(turns.take().now_or_never().flatten().is_some());
    }
}
