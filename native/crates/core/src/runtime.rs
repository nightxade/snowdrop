//! The clock, timers and tasks, passed in so that tests decide what time it is.

use std::cell::Cell;
use std::fmt;
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;

use futures_channel::oneshot;
use futures_util::future::{AbortHandle, Either, LocalBoxFuture, abortable, select};
use futures_util::{FutureExt, pin_mut};
use snowdrop_domain::ids::Millis;

/// What the main loop of a real app, or a test, provides.
pub trait Platform {
    fn now(&self) -> Millis;
    /// Runs `then` once `delay` has passed. Called on the thread everything else runs on.
    fn after(&self, delay: Duration, then: Box<dyn FnOnce()>);
    fn spawn(&self, task: LocalBoxFuture<'static, ()>);
}

#[derive(Clone)]
pub struct Runtime(Rc<dyn Platform>);

impl fmt::Debug for Runtime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Runtime").finish()
    }
}

impl Runtime {
    pub fn new(platform: impl Platform + 'static) -> Self {
        Self(Rc::new(platform))
    }

    /// Milliseconds since the Unix epoch.
    pub fn now(&self) -> Millis {
        self.0.now()
    }

    /// Runs `then` after `delay`, unless the timer is dropped first.
    pub fn after(&self, delay: Duration, then: impl FnOnce() + 'static) -> Timer {
        let live = Rc::new(Cell::new(true));
        let still = Rc::clone(&live);
        self.0.after(
            delay,
            Box::new(move || {
                if still.replace(false) {
                    then();
                }
            }),
        );
        Timer { live }
    }

    pub async fn sleep(&self, delay: Duration) {
        let (done, wait) = oneshot::channel();
        let _timer = self.after(delay, move || {
            // Nobody is waiting any more.
            let _ = done.send(());
        });
        let _ = wait.await;
    }

    /// `None` if `work` was not done in time. It is dropped then.
    pub async fn timeout<T>(&self, limit: Duration, work: impl Future<Output = T>) -> Option<T> {
        let late = self.sleep(limit);
        pin_mut!(work, late);
        match select(work, late).await {
            Either::Left((result, _)) => Some(result),
            Either::Right(_) => None,
        }
    }

    /// Runs `work` beside everything else, until it ends or the task is dropped.
    pub fn spawn(&self, work: impl Future<Output = ()> + 'static) -> Task {
        let (work, abort) = abortable(work);
        self.0.spawn(work.map(|_| ()).boxed_local());
        Task { abort: Some(abort) }
    }
}

impl Runtime {
    /// Runs `work` to its end whether or not anyone waits for the answer.
    pub fn see_through<T: 'static, W: Future<Output = T> + 'static>(
        &self,
        work: W,
    ) -> impl Future<Output = T> + use<T, W> {
        let (done, wait) = oneshot::channel();
        self.spawn(async move {
            // Nobody has to be waiting.
            let _ = done.send(work.await);
        })
        .detach();
        async move {
            match wait.await {
                Ok(answer) => answer,
                // The app is going away, and whoever waits with it.
                Err(_) => std::future::pending().await,
            }
        }
    }
}

/// A timer that has not run yet; dropping it cancels it.
#[must_use = "dropping it cancels the timer"]
#[derive(Debug)]
pub struct Timer {
    live: Rc<Cell<bool>>,
}

impl Timer {
    pub fn is_pending(&self) -> bool {
        self.live.get()
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.live.set(false);
    }
}

/// Work running on its own; dropping it stops the work where it next waits.
#[must_use = "dropping it stops the work"]
#[derive(Debug)]
pub struct Task {
    abort: Option<AbortHandle>,
}

impl Task {
    /// Lets the work run to its end with nobody holding it.
    pub fn detach(mut self) {
        self.abort = None;
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        if let Some(abort) = &self.abort {
            abort.abort();
        }
    }
}
