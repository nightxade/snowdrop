//! The app is closing: whoever waits for a slow answer from the backend stops waiting.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::{Either, Shared, select};
use futures_util::pin_mut;

struct Inner {
    close: Cell<Option<oneshot::Sender<()>>>,
    closed: Shared<oneshot::Receiver<()>>,
}

/// Cheap to clone: the clones close together, once and for good.
#[derive(Clone)]
pub struct Closing(Rc<Inner>);

impl Default for Closing {
    fn default() -> Self {
        let (close, closed) = oneshot::channel();
        Self(Rc::new(Inner {
            close: Cell::new(Some(close)),
            closed: closed.shared(),
        }))
    }
}

impl fmt::Debug for Closing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Closing").finish_non_exhaustive()
    }
}

impl Closing {
    pub fn close(&self) {
        if let Some(close) = self.0.close.take() {
            // `closed` is there as long as `self` is.
            let _ = close.send(());
        }
    }

    /// `None` if the app closed first. `work` is dropped then.
    pub async fn unless_closed<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let closed = self.0.closed.clone();
        pin_mut!(work);
        match select(closed, work).await {
            Either::Left(_) => None,
            Either::Right((answer, _)) => Some(answer),
        }
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::testing::TestRuntime;

    #[test]
    fn closing_ends_the_wait_for_what_never_comes_and_for_what_is_asked_after() {
        let mut time = TestRuntime::starting_at(0);
        let closing = Closing::default();
        let answers = Rc::new(RefCell::new(Vec::new()));
        let runtime = time.runtime.clone();
        let ask = |name: &'static str, never: bool| {
            let (closing, answers) = (closing.clone(), Rc::clone(&answers));
            let work = async move {
                if never {
                    std::future::pending::<()>().await;
                }
                name
            };
            runtime
                .spawn(async move {
                    let answer = closing.unless_closed(work).await;
                    answers.borrow_mut().push((name, answer.is_some()));
                })
                .detach();
        };
        ask("answered", false);
        ask("slow", true);
        time.settle();
        assert_eq!(*answers.borrow(), [("answered", true)]);

        closing.close();
        closing.close();
        ask("late", false);
        time.settle();
        let after = &answers.borrow()[1..];
        assert_eq!(after, [("slow", false), ("late", false)]);
    }
}
