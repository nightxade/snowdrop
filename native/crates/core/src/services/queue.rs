//! One thing after another.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use futures_channel::{mpsc, oneshot};
use futures_util::StreamExt;
use futures_util::future::LocalBoxFuture;

use crate::error::Result;
use crate::runtime::{Runtime, Task};

struct Job {
    /// For the log, if it fails.
    name: &'static str,
    work: LocalBoxFuture<'static, Result<()>>,
}

/// Runs what it is given in that order, each to its end before the next begins. One that fails is
/// logged and does not stop the rest. Dropping the queue stops it where it next waits.
pub struct Queue {
    jobs: mpsc::UnboundedSender<Job>,
    left: Rc<Cell<usize>>,
    _worker: Task,
}

impl fmt::Debug for Queue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Queue({} left)", self.left.get())
    }
}

impl Queue {
    pub fn new(runtime: &Runtime) -> Self {
        let (jobs, mut asked) = mpsc::unbounded::<Job>();
        let left = Rc::new(Cell::new(0));
        let done = Rc::clone(&left);
        let worker = runtime.spawn(async move {
            while let Some(job) = asked.next().await {
                if let Err(error) = job.work.await {
                    log::error!("{} failed: {error}", job.name);
                }
                done.set(done.get() - 1);
            }
        });
        Self {
            jobs,
            left,
            _worker: worker,
        }
    }

    pub fn push(&self, name: &'static str, work: impl Future<Output = Result<()>> + 'static) {
        let work = Box::pin(work);
        if self.jobs.unbounded_send(Job { name, work }).is_ok() {
            self.left.set(self.left.get() + 1);
        }
    }

    /// Something waits or is being done.
    pub fn is_busy(&self) -> bool {
        self.left.get() > 0
    }

    /// Waits until everything pushed so far is done.
    pub fn idle(&self) -> impl Future<Output = ()> + use<> {
        let (done, wait) = oneshot::channel();
        self.push("waiting", async move {
            // Nobody has to be waiting.
            let _ = done.send(());
            Ok(())
        });
        async move {
            let _ = wait.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Duration;

    use super::*;
    use crate::error::{Error, ErrorKind};
    use crate::testing::TestRuntime;

    #[test]
    fn jobs_run_one_after_another_and_a_failure_stops_none() {
        let mut time = TestRuntime::starting_at(0);
        let queue = Queue::new(&time.runtime);
        let seen = Rc::new(RefCell::new(Vec::new()));
        for (n, wait) in [(1, 30), (2, 10), (3, 20)] {
            let (seen, runtime) = (Rc::clone(&seen), time.runtime.clone());
            queue.push("counting", async move {
                seen.borrow_mut().push(n);
                runtime.sleep(Duration::from_millis(wait)).await;
                seen.borrow_mut().push(n);
                Err(Error::new(ErrorKind::Internal, ""))
            });
        }
        assert!(queue.is_busy());
        time.block_on(queue.idle());
        assert_eq!(*seen.borrow(), [1, 1, 2, 2, 3, 3]);
        time.settle();
        assert!(!queue.is_busy());
    }

    #[test]
    fn a_dropped_queue_does_no_more() {
        let mut time = TestRuntime::starting_at(0);
        let queue = Queue::new(&time.runtime);
        let done = Rc::new(Cell::new(false));
        let (runtime, set) = (time.runtime.clone(), Rc::clone(&done));
        queue.push("sleeping", async move {
            runtime.sleep(Duration::from_millis(5)).await;
            set.set(true);
            Ok(())
        });
        time.settle();
        drop(queue);
        time.advance(Duration::from_millis(50));
        assert!(!done.get());
    }
}
