//! Freezes of the window go into the log, with what was on screen and nothing of what it said.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;
use snowdrop_app::Snowdrop;
use snowdrop_core::stores::ui::{Modal, Ui};

/// How often the window shows that it still answers.
const BEAT: Duration = Duration::from_millis(250);
/// A beat this much too late is a freeze.
const TOO_LATE: Duration = Duration::from_millis(500);
/// At most one is told in this time.
const QUIET: Duration = Duration::from_secs(5);

/// Watches a window for freezes until it is dropped.
pub struct Freezes(Option<glib::SourceId>);

impl Freezes {
    pub fn watch(app: &Rc<Snowdrop>, window: &gtk::ApplicationWindow) -> Self {
        let (app, window) = (Rc::downgrade(app), window.downgrade());
        let mut beats = Beats::new(Instant::now());
        Self(Some(glib::timeout_add_local(BEAT, move || {
            if let Some((app, window)) = app.upgrade().zip(window.upgrade())
                && let Some(late) = beats.beat(Instant::now(), window.is_visible())
            {
                let shows = on_screen(&app.stores.ui.get());
                log::warn!(
                    "the window froze for {} ms, showing {shows}",
                    late.as_millis()
                );
            }
            glib::ControlFlow::Continue
        })))
    }
}

impl Drop for Freezes {
    fn drop(&mut self) {
        if let Some(beats) = self.0.take() {
            beats.remove();
        }
    }
}

/// Never which chat it is.
fn on_screen(ui: &Ui) -> String {
    match ui.modal() {
        Some(Modal::Settings { page }) => {
            format!("the settings ({})", page.as_deref().unwrap_or("first page"))
        }
        Some(_) => "a dialog".to_owned(),
        None if ui.selected().is_some() => "a chat".to_owned(),
        None => "no chat".to_owned(),
    }
}

struct Beats {
    last: Instant,
    told: Option<Instant>,
}

impl Beats {
    fn new(now: Instant) -> Self {
        Self {
            last: now,
            told: None,
        }
    }

    /// How late this beat is, where that is worth telling. Nobody minds while the window is hidden.
    fn beat(&mut self, now: Instant, is_shown: bool) -> Option<Duration> {
        let late = (now - self.last).saturating_sub(BEAT);
        self.last = now;
        let was_told = self.told.is_some_and(|told| now - told < QUIET);
        if !is_shown || late <= TOO_LATE || was_told {
            return None;
        }
        self.told = Some(now);
        Some(late)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATE: Duration = Duration::from_millis(900);

    /// What each beat tells that comes this long after the one before.
    fn told(beats: &[(Duration, bool)]) -> Vec<Option<u128>> {
        let mut now = Instant::now();
        let mut watch = Beats::new(now);
        let tell = |&(after, is_shown): &(Duration, bool)| {
            now += after;
            watch.beat(now, is_shown).map(|late| late.as_millis())
        };
        beats.iter().map(tell).collect()
    }

    #[test]
    fn a_late_beat_is_told_and_one_in_time_is_not() {
        assert_eq!(told(&[(BEAT, true), (LATE, true)]), [None, Some(650)]);
    }

    #[test]
    fn several_in_a_short_time_are_told_once() {
        let beats = [(LATE, true), (LATE, true), (QUIET + BEAT, true)];
        assert_eq!(told(&beats), [Some(650), None, Some(QUIET.as_millis())]);
    }

    #[test]
    fn nothing_is_told_of_a_hidden_window() {
        let beats = [(QUIET, false), (BEAT, true)];
        assert_eq!(told(&beats), [None, None]);
    }
}
