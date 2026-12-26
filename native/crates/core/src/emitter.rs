//! Calls whoever listens, at once and in the order they came.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};

type Listener<E> = Rc<dyn Fn(&E)>;

struct Listeners<E> {
    next: Cell<u64>,
    all: RefCell<Vec<(u64, Listener<E>)>>,
}

/// Cheap to clone: the clones share their listeners.
pub struct Emitter<E>(Rc<Listeners<E>>);

impl<E> Clone for Emitter<E> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<E> Default for Emitter<E> {
    fn default() -> Self {
        Self(Rc::new(Listeners {
            next: Cell::new(0),
            all: RefCell::default(),
        }))
    }
}

impl<E> fmt::Debug for Emitter<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Emitter").finish_non_exhaustive()
    }
}

impl<E: 'static> Emitter<E> {
    pub fn emit(&self, event: &E) {
        let listeners = self.0.all.borrow().clone();
        for (id, listener) in listeners {
            // One dropped by an earlier listener of this same event is not called.
            if self.0.all.borrow().iter().any(|(i, _)| *i == id) {
                listener(event);
            }
        }
    }

    /// Calls `listener` with every event, until the subscription is dropped.
    pub fn subscribe(&self, listener: impl Fn(&E) + 'static) -> Subscription {
        let id = self.0.next.get();
        self.0.next.set(id + 1);
        self.0.all.borrow_mut().push((id, Rc::new(listener)));
        let listeners = Rc::downgrade(&self.0);
        Subscription(Some(Box::new(move || remove(&listeners, id))))
    }
}

fn remove<E>(listeners: &Weak<Listeners<E>>, id: u64) {
    let Some(listeners) = listeners.upgrade() else {
        return;
    };
    let mut all = listeners.all.borrow_mut();
    let gone = all
        .iter()
        .position(|(i, _)| *i == id)
        .map(|at| all.remove(at));
    // The listener may own other subscriptions, whose drop needs the list again.
    drop(all);
    drop(gone);
}

/// Keeps a listener called; dropping it ends that.
#[must_use = "dropping it stops the listener"]
pub struct Subscription(Option<Box<dyn FnOnce()>>);

impl fmt::Debug for Subscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Subscription").finish_non_exhaustive()
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(end) = self.0.take() {
            end();
        }
    }
}
