//! The clock, timers and tasks of GTK's main loop.

use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use gtk::glib;
use snowdrop_core::Runtime;
use snowdrop_core::runtime::Platform;
use snowdrop_domain::ids::Millis;

/// `GLib` counts a timer's milliseconds in 32 bits, and a muted chat can have a year to go.
const LONGEST: Duration = Duration::from_secs(24 * 60 * 60);

/// Everything on the thread that made it, the main one.
pub fn runtime() -> Runtime {
    Runtime::new(MainLoop)
}

struct MainLoop;

impl Platform for MainLoop {
    fn now(&self) -> Millis {
        glib::real_time() / 1000
    }

    fn after(&self, delay: Duration, then: Box<dyn FnOnce()>) {
        glib::spawn_future_local(async move {
            for part in parts(delay) {
                glib::timeout_future(part).await;
            }
            then();
        });
    }

    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        glib::spawn_future_local(task);
    }
}

/// `delay` in pieces a timer can take. There is always one, so that even no delay lets go first.
fn parts(delay: Duration) -> impl Iterator<Item = Duration> {
    let mut left = Some(delay);
    std::iter::from_fn(move || {
        let part = left?.min(LONGEST);
        left = left?.checked_sub(part).filter(|left| !left.is_zero());
        Some(part)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_delay_is_waited_for_in_pieces() {
        let hours = |h: u64| Duration::from_secs(h * 60 * 60);
        assert_eq!(parts(Duration::ZERO).collect::<Vec<_>>(), [Duration::ZERO]);
        assert_eq!(parts(hours(24)).collect::<Vec<_>>(), [hours(24)]);
        assert_eq!(
            parts(hours(50)).collect::<Vec<_>>(),
            [hours(24), hours(24), hours(2)]
        );
        assert_eq!(parts(hours(24 * 365)).count(), 365);
    }
}
