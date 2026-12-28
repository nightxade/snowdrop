//! The message history, off the thread everything else runs on.

use std::fmt;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;

use futures_channel::oneshot;
use futures_util::future::LocalBoxFuture;
use snowdrop_history::{History, HistoryError};

use crate::error::{Error, ErrorKind, Result};
use crate::working::Working;

type Job = Box<dyn FnOnce(&mut History) + Send>;

impl From<HistoryError> for Error {
    fn from(error: HistoryError) -> Self {
        let kind = match error {
            HistoryError::Cancelled => ErrorKind::Cancelled,
            _ => ErrorKind::Io,
        };
        Self::new(kind, error.to_string())
    }
}

/// Where the work on the history is done. Cheap to clone: the clones share one history.
#[derive(Clone)]
pub struct Archive(Rc<Place>);

enum Place {
    Thread(mpsc::Sender<Job>),
    /// On the spot, so that a test's virtual time never waits for a real thread.
    #[cfg(feature = "testing")]
    Here {
        history: Box<std::cell::RefCell<History>>,
        steps: std::cell::RefCell<std::collections::VecDeque<Step>>,
    },
}

/// What happens to one call, in a test.
#[cfg(feature = "testing")]
#[derive(Debug)]
pub enum Step {
    Pass,
    /// Nothing is done and the call fails, as on a full disk.
    Fail,
    /// It is done, and answered once the test says so.
    Hold(oneshot::Receiver<()>),
}

impl fmt::Debug for Archive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Archive").finish_non_exhaustive()
    }
}

impl Archive {
    /// Gives `history` a thread of its own. It is closed once the last clone is dropped and
    /// everything asked before is done.
    pub fn on_a_thread(mut history: History) -> Result<Self> {
        let (jobs, asked) = mpsc::channel::<Job>();
        thread::Builder::new()
            .name("history".into())
            .spawn(move || {
                for job in asked {
                    job(&mut history);
                }
            })
            .map_err(|error| Error::new(ErrorKind::Io, error.to_string()))?;
        Ok(Self(Rc::new(Place::Thread(jobs))))
    }

    #[cfg(feature = "testing")]
    pub fn here(history: History) -> Self {
        Self(Rc::new(Place::Here {
            history: Box::new(history.into()),
            steps: std::cell::RefCell::default(),
        }))
    }

    /// What happens to the next calls, in order. After them everything passes again.
    #[cfg(feature = "testing")]
    pub fn script(&self, next: impl IntoIterator<Item = Step>) {
        if let Place::Here { steps, .. } = &*self.0 {
            steps.replace(next.into_iter().collect());
        }
    }

    /// Runs `work` after everything asked before it. It is asked for by this call, not by the
    /// first poll, and happens even if nobody waits for the answer: a write that was begun is
    /// never half meant.
    pub fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut History) -> Result<T, HistoryError> + Send + 'static,
    ) -> LocalBoxFuture<'static, Result<T>> {
        let (answer, wait) = oneshot::channel();
        #[cfg(feature = "testing")]
        let step = match &*self.0 {
            Place::Here { steps, .. } => steps.borrow_mut().pop_front(),
            Place::Thread(_) => None,
        };
        #[cfg(feature = "testing")]
        if matches!(step, Some(Step::Fail)) {
            return Box::pin(async {
                crate::testing::give_way().await;
                Err(Error::new(ErrorKind::Io, "the disk is full"))
            });
        }
        let job: Job = Box::new(move |history| {
            // Nobody has to be waiting.
            let _ = answer.send(work(history));
        });
        match &*self.0 {
            // A thread that is gone took `answer` with it, which the wait below reports.
            Place::Thread(jobs) => drop(jobs.send(job)),
            #[cfg(feature = "testing")]
            Place::Here { history, .. } => job(&mut history.borrow_mut()),
        }
        let working = Working::begin();
        Box::pin(async move {
            #[cfg(feature = "testing")]
            crate::testing::give_way().await;
            #[cfg(feature = "testing")]
            if let Some(Step::Hold(until)) = step {
                let _ = until.await;
            }
            let done = wait.await;
            drop(working);
            match done {
                Ok(result) => result.map_err(Into::into),
                Err(_) => Err(Error::new(ErrorKind::Internal, "the history has stopped")),
            }
        })
    }

    /// Waits until everything asked so far is done.
    pub async fn idle(&self) -> Result<()> {
        self.run(|_| Ok(())).await
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use futures_executor::block_on;
    use snowdrop_domain::{ConversationId, Seq};

    use super::*;
    use crate::testing::{TestRuntime, message};

    fn store(archive: &Archive, sent_at: i64) -> LocalBoxFuture<'static, Result<Seq>> {
        archive.run(move |h| {
            h.upsert(message("ana", sent_at), |_, new| new)?;
            h.allocate_seq()
        })
    }

    fn count(archive: &Archive) -> u64 {
        block_on(archive.run(|h| h.count(&ConversationId::group("default")))).expect("counted")
    }

    #[test]
    fn work_is_done_in_the_order_asked_even_if_nobody_waits() {
        let archive = Archive::on_a_thread(History::in_memory().expect("opens")).expect("starts");
        drop(store(&archive, 1));
        drop(store(&archive, 2));
        assert_eq!(count(&archive), 2);
    }

    #[test]
    fn a_failure_comes_back_as_the_apps_error() {
        let archive = Archive::here(History::in_memory().expect("opens"));
        let failed = block_on(archive.run(|_| Err::<(), _>(HistoryError::Cancelled)));
        assert_eq!(failed.expect_err("failed").kind, ErrorKind::Cancelled);
    }

    #[test]
    fn work_that_panics_fails_what_follows_instead_of_hanging_it() {
        let archive = Archive::on_a_thread(History::in_memory().expect("opens")).expect("starts");
        let broken =
            block_on(archive.run(|_| -> Result<(), HistoryError> { panic!("on purpose") }));
        assert_eq!(broken.expect_err("failed").kind, ErrorKind::Internal);
        let after = block_on(archive.idle());
        assert_eq!(after.expect_err("failed").kind, ErrorKind::Internal);
    }

    /// Otherwise a test could rely on an order that the real thread never gives.
    #[test]
    fn an_answer_never_comes_at_once_in_a_test_either() {
        let mut time = TestRuntime::starting_at(0);
        let archive = Archive::here(History::in_memory().expect("opens"));
        let done = Rc::new(Cell::new(0));
        for step in [1, 2] {
            let (archive, done) = (archive.clone(), Rc::clone(&done));
            let work = async move {
                assert_eq!(done.get(), 0, "both start before either ends");
                archive.idle().await.expect("done");
                done.set(done.get() + step);
            };
            time.runtime.spawn(work).detach();
        }
        time.settle();
        assert_eq!(done.get(), 3);
    }
}
