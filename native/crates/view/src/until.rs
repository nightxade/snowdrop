//! Work in the history that ends with what waits for it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use snowdrop_history::Scan;

/// Dropped, it ends the scans made with it.
#[derive(Default)]
pub struct Until(Arc<AtomicBool>);

impl Until {
    /// What makes the scan, on the thread of the history.
    pub fn scan(&self) -> impl FnOnce() -> Scan<'static> + Send + use<> {
        let stop = Arc::clone(&self.0);
        move || Scan::new(stop)
    }
}

impl Drop for Until {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}
