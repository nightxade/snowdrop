use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use snowdrop_domain::Message;

use crate::HistoryError;

/// What a long scan has to say while it runs.
#[derive(Debug)]
pub enum Progress<'a> {
    /// A search's matches so far, in result order, each time a slice added some.
    Matches(&'a [Message]),
    /// Messages looked at so far, out of all stored.
    Scanned { done: u64, total: u64 },
}

type Listener<'a> = Box<dyn FnMut(Progress<'_>) + 'a>;

/// Control over a long scan: a flag any thread may set to abandon it, and a listener.
#[derive(Default)]
pub struct Scan<'a> {
    cancel: Arc<AtomicBool>,
    listener: Option<Listener<'a>>,
}

impl<'a> Scan<'a> {
    /// A scan that is abandoned once `cancel` is set.
    pub fn new(cancel: Arc<AtomicBool>) -> Self {
        Self {
            cancel,
            listener: None,
        }
    }

    #[must_use]
    pub fn on_progress(mut self, listener: impl FnMut(Progress<'_>) + 'a) -> Self {
        self.listener = Some(Box::new(listener));
        self
    }

    pub(crate) fn check(&self) -> Result<(), HistoryError> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(HistoryError::Cancelled)
        } else {
            Ok(())
        }
    }

    pub(crate) fn report(&mut self, progress: Progress<'_>) {
        if let Some(listener) = &mut self.listener {
            listener(progress);
        }
    }
}

impl fmt::Debug for Scan<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scan")
            .field("cancel", &self.cancel)
            .finish_non_exhaustive()
    }
}
