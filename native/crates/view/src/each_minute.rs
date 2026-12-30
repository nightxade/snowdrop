//! What tells of "today" or of the time that is left is another as time goes by.

use std::cell::RefCell;
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use snowdrop_core::{Runtime, Timer};

const MINUTE: Duration = Duration::from_secs(60);

type Next = RefCell<Option<Timer>>;

/// Does something once a minute, for as long as this is kept.
#[must_use = "dropping it stops it"]
pub struct EachMinute {
    _next: Rc<Next>,
}

impl fmt::Debug for EachMinute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EachMinute").finish_non_exhaustive()
    }
}

impl EachMinute {
    pub fn new(runtime: &Runtime, f: impl Fn() + 'static) -> Self {
        let next = Rc::default();
        wait(runtime, &next, f);
        Self { _next: next }
    }
}

fn wait(runtime: &Runtime, next: &Rc<Next>, f: impl Fn() + 'static) {
    let of: Weak<Next> = Rc::downgrade(next);
    let again = runtime.clone();
    let timer = runtime.after(MINUTE, move || {
        f();
        // That may have been the end of it.
        if let Some(next) = of.upgrade() {
            wait(&again, &next, f);
        }
    });
    next.replace(Some(timer));
}
