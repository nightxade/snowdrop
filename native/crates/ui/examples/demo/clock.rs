//! The clock of the demo: always the same afternoon. For a person it runs. For a journey it stands
//! still, and goes on only while the journey waits for something: nothing it does can come too late,
//! however slow the computer is, and nobody sits out the time that has to pass.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use gtk::glib;
use snowdrop_core::Runtime;
use snowdrop_core::runtime::Platform;
use snowdrop_core::working::is_working;
use snowdrop_domain::ids::Millis;
use snowdrop_ui::runtime;

/// 30 September 2026, 15:30 UTC.
pub const START: Millis = 1_790_782_200_000;
/// How often time goes on that nobody asks to.
const TICK: Duration = Duration::from_millis(10);

type Then = Box<dyn FnOnce()>;

/// One for the whole program, so that all of it has the same time.
#[derive(Clone)]
pub struct Clock(Rc<Inner>);

struct Inner {
    main_loop: Runtime,
    now: Cell<Millis>,
    /// What is to be done, and when, in the order it was asked for.
    timers: RefCell<Vec<(Millis, Then)>>,
}

impl Clock {
    pub fn new(stands_still: bool) -> Self {
        let clock = Self(Rc::new(Inner {
            main_loop: runtime(),
            now: Cell::new(START),
            timers: RefCell::default(),
        }));
        if !stands_still {
            clock.runs();
        }
        clock
    }

    /// From now on time goes by itself.
    pub fn runs(&self) {
        let (this, real) = (self.clone(), self.0.main_loop.clone());
        let ahead = self.now() - real.now();
        let passes = async move {
            loop {
                real.sleep(TICK).await;
                this.pass_until(real.now() + ahead).await;
            }
        };
        self.0.main_loop.spawn(passes).detach();
    }

    /// Lets so much time pass, with all that happens in it.
    pub async fn pass(&self, time: Duration) {
        let end = self.now() + millis(time);
        self.pass_until(end).await;
    }

    async fn pass_until(&self, end: Millis) {
        while let Some((at, then)) = self.next_until(end) {
            self.0.now.set(at.max(self.now()));
            then();
            // What that leads to comes first: it may be for before the next one.
            settle().await;
        }
        self.0.now.set(end.max(self.now()));
    }

    fn next_until(&self, end: Millis) -> Option<(Millis, Then)> {
        let mut timers = self.0.timers.borrow_mut();
        let ats = timers.iter().map(|(at, _)| *at).enumerate();
        let (first, _) = ats.filter(|(_, at)| *at <= end).min_by_key(|(_, at)| *at)?;
        Some(timers.remove(first))
    }
}

/// Waits until everything that can go on without time has done so.
async fn settle() {
    loop {
        glib::timeout_future_with_priority(glib::Priority::LOW, Duration::ZERO).await;
        if !is_working() {
            return;
        }
        glib::timeout_future(Duration::from_millis(1)).await;
    }
}

fn millis(time: Duration) -> Millis {
    Millis::try_from(time.as_millis()).unwrap_or(Millis::MAX / 2)
}

impl Platform for Clock {
    fn now(&self) -> Millis {
        self.0.now.get()
    }

    fn after(&self, delay: Duration, then: Then) {
        if delay.is_zero() {
            self.spawn(Box::pin(async move { then() }));
            return;
        }
        // No less than was asked for.
        let at = self.now() + millis(delay + Duration::from_nanos(999_999));
        self.0.timers.borrow_mut().push((at, then));
    }

    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        self.0.main_loop.spawn(task).detach();
    }
}
