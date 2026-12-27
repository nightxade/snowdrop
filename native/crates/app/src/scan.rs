//! Long looks through the history, with how far they are.

use std::future::ready;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_channel::mpsc;
use futures_util::StreamExt;
use futures_util::future::{LocalBoxFuture, join};
use snowdrop_core::archive::Archive;
use snowdrop_core::error::Result;
use snowdrop_history::{History, HistoryError, Progress, Scan};

/// Nobody waits for the answer any more.
struct GiveUp(Arc<AtomicBool>);

impl Drop for GiveUp {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn percent(done: u64, total: u64) -> u8 {
    let rounded = (done.saturating_mul(200) + total).checked_div(total.saturating_mul(2));
    rounded.map_or(100, |percent| u8::try_from(percent).unwrap_or(100))
}

/// `on_progress` hears the percents. The work stops when what this gives is dropped; what it has
/// done by then stays.
pub fn scan<T: Send + 'static>(
    archive: &Archive,
    mut on_progress: impl FnMut(u8) + 'static,
    work: impl FnOnce(&mut History, &mut Scan<'_>) -> Result<T, HistoryError> + Send + 'static,
) -> LocalBoxFuture<'static, Result<T>> {
    let give_up = GiveUp(Arc::default());
    let is_over = Arc::clone(&give_up.0);
    let (tell, heard) = mpsc::unbounded();
    let answer = archive.run(move |history| {
        let mut last = None;
        let listen = move |progress: Progress<'_>| {
            if let Progress::Scanned { done, total } = progress {
                let now = percent(done, total);
                if last.replace(now) != Some(now) {
                    // It may be given up by now.
                    let _ = tell.unbounded_send(now);
                }
            }
        };
        work(history, &mut Scan::new(is_over).on_progress(listen))
    });
    let listening = heard.for_each(move |percent| {
        on_progress(percent);
        ready(())
    });
    Box::pin(async move {
        let _give_up = give_up;
        // What tells goes with the work, which ends the listening.
        join(answer, listening).await.0
    })
}

#[cfg(test)]
mod tests {
    use super::percent;

    #[test]
    fn percents_are_rounded_and_nothing_is_all_of_nothing() {
        let all = [(0, 0), (0, 3), (1, 3), (1, 200), (2, 3), (3, 3)];
        assert_eq!(
            all.map(|(done, of)| percent(done, of)),
            [100, 0, 33, 1, 67, 100]
        );
    }
}
