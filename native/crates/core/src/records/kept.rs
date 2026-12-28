//! Records that stay on this computer, encrypted.

use std::cell::RefCell;
use std::fmt;

use futures_channel::{mpsc, oneshot};
use futures_util::StreamExt;
use futures_util::future::{LocalBoxFuture, pending};
use indexmap::IndexMap;
use snowdrop_history::{History, HistoryError};

use super::{MemoryRecords, Records};
use crate::archive::Archive;
use crate::emitter::Emitter;
use crate::error::{Error, Result};
use crate::runtime::Runtime;

enum Step {
    /// The record of this name is being written, or removed.
    Write(String, LocalBoxFuture<'static, Result<()>>),
    /// Someone waits for what was asked before.
    Tell(oneshot::Sender<Result<()>>),
}

/// They are read once, and are in memory from then on. Each change is written in the background,
/// in the order they were made.
pub struct KeptRecords {
    held: MemoryRecords,
    archive: Archive,
    steps: mpsc::UnboundedSender<Step>,
    failures: Emitter<Error>,
}

impl fmt::Debug for KeptRecords {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeptRecords").finish_non_exhaustive()
    }
}

impl KeptRecords {
    pub async fn read(runtime: &Runtime, archive: Archive) -> Result<Self> {
        let kept = archive.run(History::records).await?;
        let (steps, asked) = mpsc::unbounded();
        let failures = Emitter::default();
        // It goes on without the records until what they asked for is done.
        runtime.spawn(follow(asked, failures.clone())).detach();
        Ok(Self {
            held: MemoryRecords(RefCell::new(kept.into_iter().collect())),
            archive,
            steps,
            failures,
        })
    }

    fn write(
        &self,
        key: &str,
        work: impl FnOnce(&mut History) -> Result<(), HistoryError> + Send + 'static,
    ) {
        self.ask(Step::Write(key.to_owned(), self.archive.run(work)));
    }

    fn ask(&self, step: Step) {
        // Without anyone to follow it the app is going away, and the write happens all the same.
        let _ = self.steps.unbounded_send(step);
    }
}

async fn follow(mut steps: mpsc::UnboundedReceiver<Step>, failures: Emitter<Error>) {
    // The records whose last write was refused, and why.
    let mut refused = IndexMap::<String, Error>::new();
    while let Some(step) = steps.next().await {
        match step {
            Step::Write(key, written) => match written.await {
                Ok(()) => {
                    refused.shift_remove(&key);
                }
                Err(error) => {
                    log::warn!("a record could not be stored: {error}");
                    failures.emit(&error);
                    refused.insert(key, error);
                }
            },
            Step::Tell(whom) => {
                let first = refused.values().next().cloned();
                // They may have given up waiting.
                let _ = whom.send(first.map_or(Ok(()), Err));
            }
        }
    }
}

impl Records for KeptRecords {
    fn get(&self, key: &str) -> Option<String> {
        self.held.get(key)
    }

    fn set(&self, key: &str, value: &str) -> Result<()> {
        self.held.set(key, value)?;
        let (name, value) = (key.to_owned(), value.to_owned());
        self.write(key, move |history| history.put_record(&name, &value));
        Ok(())
    }

    fn remove(&self, key: &str) -> Result<()> {
        self.held.remove(key)?;
        let name = key.to_owned();
        self.write(key, move |history| history.remove_record(&name));
        Ok(())
    }

    fn keys(&self) -> Vec<String> {
        self.held.keys()
    }

    fn stored(&self) -> LocalBoxFuture<'static, Result<()>> {
        let (tell, told) = oneshot::channel();
        self.ask(Step::Tell(tell));
        Box::pin(async move {
            match told.await {
                Ok(stored) => stored,
                // The app is going away, and whoever waits with it.
                Err(_) => pending().await,
            }
        })
    }

    fn failures(&self) -> Option<&Emitter<Error>> {
        Some(&self.failures)
    }
}
