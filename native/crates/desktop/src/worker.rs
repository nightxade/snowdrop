//! The threads the shell works on.

use std::future::{Future, pending};
use std::panic::resume_unwind;

use snowdrop_core::working::Working;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// Runs the shell's work beside the window. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Worker(Handle);

impl Worker {
    pub fn new(threads: Handle) -> Self {
        Self(threads)
    }

    pub(crate) fn threads(&self) -> &Handle {
        &self.0
    }

    /// Starts `work` now. It runs to its end, whether or not the answer is waited for.
    pub fn run<T, W>(&self, work: W) -> impl Future<Output = T> + use<T, W>
    where
        T: Send + 'static,
        W: Future<Output = T> + Send + 'static,
    {
        answer(self.0.spawn(work))
    }

    /// The same for work that blocks: files, mostly.
    pub fn block<T, W>(&self, work: W) -> impl Future<Output = T> + use<T, W>
    where
        T: Send + 'static,
        W: FnOnce() -> T + Send + 'static,
    {
        let (working, work) = (Working::begin(), answer(self.0.spawn_blocking(work)));
        async move {
            let done = work.await;
            drop(working);
            done
        }
    }
}

async fn answer<T>(work: JoinHandle<T>) -> T {
    match work.await {
        Ok(answer) => answer,
        Err(error) if error.is_panic() => resume_unwind(error.into_panic()),
        // The threads are gone: the app is closing, and whoever waits goes with it.
        Err(_) => pending().await,
    }
}
