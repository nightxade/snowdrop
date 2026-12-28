//! Work that would hold up the window.

use std::any::Any;
use std::future::Future;

use gtk::gio;
use snowdrop_core::working::Working;

/// Does `work` on another thread, from now on. The error is that it panicked.
pub fn in_background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> impl Future<Output = Result<T, Box<dyn Any + Send>>> {
    let (working, work) = (Working::begin(), gio::spawn_blocking(work));
    async move {
        let done = work.await;
        drop(working);
        done
    }
}
