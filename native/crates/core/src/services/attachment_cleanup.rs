//! Drops what signal-cli keeps of the files of messages that left the app for good.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use indexmap::{IndexMap, IndexSet};
use snowdrop_domain::Message;
use snowdrop_domain::attachments::{attachment_ids_of, is_deletable_attachment_id};
use snowdrop_history::Scan;

use super::{App, Queue};
use crate::backend::Feature;
use crate::error::ErrorKind;

const BATCH: usize = 200;
/// Failed ids kept for another try.
const MAX_RETRY_IDS: usize = 2_000;
/// Answered failures before an id is given up.
const MAX_ATTEMPTS: u32 = 3;

/// Whether a failure says anything about the call. When signal-cli was never reached, or gave no
/// answer, no try is spent.
fn was_answered(kind: ErrorKind) -> bool {
    use ErrorKind as K;
    !matches!(
        kind,
        K::Unreachable
            | K::ConnectionLost
            | K::Timeout
            | K::Cancelled
            | K::StorageLocked
            | K::Aborted
            | K::NotInstalled
            | K::Config
            | K::NoAccount
            | K::AccountUnavailable
            | K::AccountRequired
            | K::VaultCorrupt
            | K::VaultBlobCorrupt
            | K::NoRamDir
    )
}

struct Work {
    app: Rc<App>,
    /// Released while a run is waiting or under way: they join the next one, so that a burst of
    /// expiries costs one scan of the history.
    pending: RefCell<IndexSet<String>>,
    /// Ids whose removal failed, with the tries spent.
    failed: RefCell<IndexMap<String, u32>>,
    queued: Cell<bool>,
}

struct Inner {
    work: Rc<Work>,
    /// One run at a time, so two scans never race each other's answers.
    queue: Queue,
}

#[derive(Clone)]
pub struct AttachmentCleanup(Rc<Inner>);

impl fmt::Debug for AttachmentCleanup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttachmentCleanup").finish_non_exhaustive()
    }
}

impl AttachmentCleanup {
    pub fn new(app: Rc<App>) -> Self {
        let queue = Queue::new(&app.runtime);
        Self(Rc::new(Inner {
            work: Rc::new(Work {
                app,
                pending: RefCell::default(),
                failed: RefCell::default(),
                queued: Cell::new(false),
            }),
            queue,
        }))
    }

    /// These messages left for good (already removed from the history, or their attachments
    /// cleared). Returns at once; the work follows.
    pub fn release<'a>(&self, messages: impl IntoIterator<Item = &'a Message>) {
        let work = &self.0.work;
        if !work.app.can(Feature::AttachmentDelete) {
            return;
        }
        let ids: Vec<String> = messages
            .into_iter()
            .flat_map(attachment_ids_of)
            .map(str::to_owned)
            .collect();
        if ids.is_empty() {
            return;
        }
        work.pending.borrow_mut().extend(ids);
        self.schedule();
    }

    /// Tries again what an earlier run could not remove (on connect).
    pub fn retry(&self) {
        let work = &self.0.work;
        if !work.failed.borrow().is_empty() && work.app.can(Feature::AttachmentDelete) {
            self.schedule();
        }
    }

    /// Waits until everything released so far has been handled.
    pub fn idle(&self) -> impl Future<Output = ()> + use<> {
        self.0.queue.idle()
    }

    fn schedule(&self) {
        if self.0.work.queued.replace(true) {
            return;
        }
        let work = Rc::clone(&self.0.work);
        self.0.queue.push("deleting attachments", async move {
            work.run().await;
            Ok(())
        });
    }
}

impl Work {
    async fn run(&self) {
        self.queued.set(false);
        let mut batch: IndexSet<String> = self.failed.borrow().keys().cloned().collect();
        batch.extend(self.pending.take());
        let (usable, refused): (Vec<String>, Vec<String>) = batch
            .into_iter()
            .partition(|id| is_deletable_attachment_id(id));
        if !refused.is_empty() {
            // Never the ids themselves: they come from a sender's file names.
            log::warn!("skipping {} attachment ids", refused.len());
            self.forget(&refused);
        }
        if usable.is_empty() {
            return;
        }
        let asked: BTreeSet<String> = usable.iter().cloned().collect();
        let scan = self.app.archive.run(move |history| {
            history.attachments_in_use(&asked, &mut Scan::new(Arc::new(AtomicBool::new(false))))
        });
        let (kept, free): (Vec<String>, Vec<String>) = match scan.await {
            Ok(used) => usable.into_iter().partition(|id| used.contains(id)),
            Err(error) => {
                log::warn!("could not look for attachments in use: {:?}", error.kind);
                // A storage failure, not an answer of signal-cli: no try is spent.
                self.requeue(usable, false);
                return;
            }
        };
        self.forget(&kept);
        let mut lost = Vec::new();
        let mut unanswered = Vec::new();
        for ids in free.chunks(BATCH) {
            match self.app.backend.delete_attachments(ids).await {
                Ok(_) => self.forget(ids),
                Err(error) => {
                    log::warn!("could not delete attachments: {:?}", error.kind);
                    if was_answered(error.kind) {
                        lost.extend_from_slice(ids);
                    } else {
                        unanswered.extend_from_slice(ids);
                    }
                }
            }
        }
        self.requeue(lost, true);
        self.requeue(unanswered, false);
    }

    fn forget(&self, ids: &[String]) {
        let mut failed = self.failed.borrow_mut();
        if failed.is_empty() {
            return;
        }
        let gone: BTreeSet<&String> = ids.iter().collect();
        failed.retain(|id, _| !gone.contains(id));
    }

    /// Remembers ids for another try, a bounded number of them and each a bounded number of
    /// times.
    fn requeue(&self, ids: Vec<String>, spend: bool) {
        let mut failed = self.failed.borrow_mut();
        let mut dropped = 0;
        for id in ids {
            let attempts = failed.get(&id).copied().unwrap_or(0) + u32::from(spend);
            if attempts >= MAX_ATTEMPTS {
                failed.shift_remove(&id);
                dropped += 1;
            } else if failed.contains_key(&id) || failed.len() < MAX_RETRY_IDS {
                failed.insert(id, attempts);
            } else {
                dropped += 1;
            }
        }
        if dropped > 0 {
            log::warn!("gave up on {dropped} attachment ids");
        }
    }
}
