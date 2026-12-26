//! What parts of the app add to and take back from: commands, key layers, what plugins contribute.

use std::fmt;
use std::rc::Rc;

use crate::emitter::Subscription;
use crate::store::Store;

/// Things added by whoever wants them there, in the order added. Cheap to clone: the clones share
/// their entries.
pub struct List<T>(Store<Vec<Rc<T>>>);

impl<T> Clone for List<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: 'static> Default for List<T> {
    fn default() -> Self {
        Self(Store::new(Vec::new()))
    }
}

impl<T> fmt::Debug for List<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("List").finish_non_exhaustive()
    }
}

impl<T: 'static> List<T> {
    pub fn add(&self, item: T) -> Entry {
        let item = Rc::new(item);
        self.0.update(|all| all.push(Rc::clone(&item)));
        let list = self.0.clone();
        Entry(Some(Box::new(move || {
            // Dropped after the change: it may add or remove something itself.
            let gone = list.update(|all| {
                let at = all.iter().position(|held| Rc::ptr_eq(held, &item));
                at.map(|at| all.remove(at))
            });
            drop(gone);
        })))
    }

    pub fn all(&self) -> Vec<Rc<T>> {
        self.0.get().clone()
    }

    pub fn is_empty(&self) -> bool {
        self.0.get().is_empty()
    }

    /// Calls `listener` when something is added or removed.
    pub fn subscribe(&self, listener: impl Fn() + 'static) -> Subscription {
        self.0.subscribe(listener)
    }
}

/// Keeps something in a [`List`]; dropping it takes it out.
#[must_use = "dropping it takes the entry out"]
pub struct Entry(Option<Box<dyn FnOnce()>>);

impl Entry {
    /// Leaves it in for good.
    pub fn keep(mut self) {
        self.0 = None;
    }
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry").finish_non_exhaustive()
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        if let Some(remove) = self.0.take() {
            remove();
        }
    }
}
