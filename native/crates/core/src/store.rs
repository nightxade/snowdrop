//! State that tells whoever watches it that it changed.

use std::cell::{Ref, RefCell};
use std::fmt;
use std::rc::Rc;

use crate::emitter::{Emitter, Subscription};

/// A value and its watchers. Cheap to clone: the clones share both.
pub struct Store<S> {
    state: Rc<RefCell<S>>,
    changed: Emitter<()>,
}

impl<S> Clone for Store<S> {
    fn clone(&self) -> Self {
        Self {
            state: Rc::clone(&self.state),
            changed: self.changed.clone(),
        }
    }
}

impl<S: Default + 'static> Default for Store<S> {
    fn default() -> Self {
        Self::new(S::default())
    }
}

impl<S> fmt::Debug for Store<S> {
    /// Without the state: it is personal.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

impl<S: 'static> Store<S> {
    pub fn new(state: S) -> Self {
        Self {
            state: Rc::new(RefCell::new(state)),
            changed: Emitter::default(),
        }
    }

    /// The state now. Let go of it before calling anything that may change the store.
    pub fn get(&self) -> Ref<'_, S> {
        self.state.borrow()
    }

    /// Changes the state, then tells every watcher. They may change it again.
    pub fn update<R>(&self, change: impl FnOnce(&mut S) -> R) -> R {
        let result = change(&mut self.state.borrow_mut());
        self.changed.emit(&());
        result
    }

    /// Calls `listener` after every change, until the subscription is dropped.
    pub fn subscribe(&self, listener: impl Fn() + 'static) -> Subscription {
        self.changed.subscribe(move |()| listener())
    }

    /// Calls `changed` with what `select` picks, now and whenever it is no longer the same.
    pub fn watch<T: PartialEq + 'static>(
        &self,
        select: impl Fn(&S) -> T + 'static,
        changed: impl Fn(&T) + 'static,
    ) -> Subscription {
        let first = select(&self.get());
        changed(&first);
        let last = RefCell::new(Rc::new(first));
        let state = Rc::downgrade(&self.state);
        self.subscribe(move || {
            let Some(state) = state.upgrade() else { return };
            let next = select(&state.borrow());
            if **last.borrow() == next {
                return;
            }
            let next = Rc::new(next);
            last.replace(Rc::clone(&next));
            changed(&next);
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log() -> (Rc<RefCell<Vec<i32>>>, impl Fn(i32) + Clone) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let into = Rc::clone(&seen);
        (seen, move |n| into.borrow_mut().push(n))
    }

    #[test]
    fn a_watcher_hears_only_changes_to_what_it_picked() {
        let store = Store::new((1, 1));
        let (seen, note) = log();
        let _watch = store.watch(|s| s.0, move |n| note(*n));
        store.update(|s| s.1 = 2);
        store.update(|s| s.0 = 3);
        store.update(|s| s.0 = 3);
        assert_eq!(*seen.borrow(), [1, 3]);
    }

    #[test]
    fn a_dropped_subscription_is_silent_even_in_the_change_that_dropped_it() {
        let store = Store::new(0);
        let (seen, note) = log();
        let second: Rc<RefCell<Option<Subscription>>> = Rc::default();
        let victim = Rc::clone(&second);
        let _first = store.subscribe(move || drop(victim.borrow_mut().take()));
        *second.borrow_mut() = Some(store.subscribe(move || note(1)));
        store.update(|s| *s = 1);
        assert!(seen.borrow().is_empty());
    }

    #[test]
    fn a_watcher_may_change_the_store() {
        let store = Store::new(0);
        let (seen, note) = log();
        let same = store.clone();
        let _watch = store.watch(
            |s| *s,
            move |n| {
                note(*n);
                if *n == 1 {
                    same.update(|s| *s = 2);
                }
            },
        );
        store.update(|s| *s = 1);
        assert_eq!(*seen.borrow(), [0, 1, 2]);
    }

    #[test]
    fn a_subscription_may_outlive_its_store_and_own_others() {
        let store = Store::new(0);
        let inner = store.subscribe(|| ());
        let outer = store.subscribe(move || {
            let _ = &inner;
        });
        drop(outer);
        let last = store.subscribe(|| ());
        drop(store);
        drop(last);
    }
}
