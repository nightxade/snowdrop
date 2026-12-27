//! What could hide everything, such as a theme or CSS, is on trial at first: it only stays if the
//! user says so in time.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use snowdrop_core::{Runtime, Timer};

/// How long the user has to keep it.
pub const TRIAL_SECONDS: u32 = 10;

type Listener = Box<dyn Fn()>;

/// Counts down. Cheap to clone.
#[derive(Clone)]
pub struct Trial(Rc<Inner>);

struct Inner {
    runtime: Runtime,
    left: Cell<Option<u32>>,
    timer: RefCell<Option<Timer>>,
    /// The time is up.
    over: Listener,
    changed: RefCell<Option<Listener>>,
}

impl fmt::Debug for Trial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Trial").field(&self.0.left).finish()
    }
}

impl Trial {
    pub fn new(runtime: Runtime, over: impl Fn() + 'static) -> Self {
        Self(Rc::new(Inner {
            runtime,
            left: Cell::default(),
            timer: RefCell::default(),
            over: Box::new(over),
            changed: RefCell::default(),
        }))
    }

    /// `changed` hears each second.
    pub fn on_change(&self, changed: impl Fn() + 'static) {
        self.0.changed.replace(Some(Box::new(changed)));
    }

    /// The seconds that are left, while there is one.
    pub fn left(&self) -> Option<u32> {
        self.0.left.get()
    }

    /// Begins, or begins again.
    pub fn begin(&self) {
        self.0.set(Some(TRIAL_SECONDS));
    }

    /// It was settled.
    pub fn end(&self) {
        self.0.set(None);
    }
}

impl Inner {
    fn set(self: &Rc<Self>, left: Option<u32>) {
        self.left.set(left);
        let timer = left.map(|left| {
            let this = Rc::downgrade(self);
            self.runtime.after(Duration::from_secs(1), move || {
                let Some(this) = this.upgrade() else { return };
                if left > 1 {
                    this.set(Some(left - 1));
                } else {
                    this.set(None);
                    (this.over)();
                }
            })
        });
        self.timer.replace(timer);
        if let Some(changed) = &*self.changed.borrow() {
            changed();
        }
    }
}
