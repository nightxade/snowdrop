//! Whether messages from before this connection are still arriving. The sidebar keeps still and
//! nothing is announced meanwhile.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use crate::runtime::{Runtime, Timer};

/// No message for this long means that all have arrived, where the backend never says.
pub const QUIET: Duration = Duration::from_millis(1_500);
/// It never lasts longer than this.
pub const CEILING: Duration = Duration::from_secs(20);
/// The same for a backend that does say: only a safety net, as what built up over a long sleep can
/// take minutes, and whatever is left when it ends flickers past and is all announced.
pub const SIGNALLED_CEILING: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The backend said so.
    CaughtUp,
    Quiet,
    Ceiling,
}

/// For the log: nothing about the messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatchUpEvent {
    /// `again`: one was still going.
    Started { strict: bool, again: bool },
    Ended {
        why: End,
        strict: bool,
        messages: u32,
    },
}

struct Run {
    strict: bool,
    messages: u32,
    /// Messages can arrive now, so silence means something.
    quiet: Option<Timer>,
    _ceiling: Timer,
}

struct Inner {
    runtime: Runtime,
    run: RefCell<Option<Run>>,
    /// Events still wait to be applied: silence from a stalled queue is not quiet.
    is_busy: Box<dyn Fn() -> bool>,
    on_event: Box<dyn Fn(CatchUpEvent)>,
}

/// Cheap to clone: the clones are the same tracker.
#[derive(Clone)]
pub struct CatchUp(Rc<Inner>);

impl fmt::Debug for CatchUp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CatchUp")
            .field("going", &self.is_going())
            .finish()
    }
}

impl CatchUp {
    pub fn new(
        runtime: Runtime,
        is_busy: impl Fn() -> bool + 'static,
        on_event: impl Fn(CatchUpEvent) + 'static,
    ) -> Self {
        Self(Rc::new(Inner {
            runtime,
            run: RefCell::new(None),
            is_busy: Box::new(is_busy),
            on_event: Box::new(on_event),
        }))
    }

    pub fn is_going(&self) -> bool {
        self.0.run.borrow().is_some()
    }

    pub fn is_strict(&self) -> bool {
        self.0.run.borrow().as_ref().is_some_and(|run| run.strict)
    }

    /// Starts, or starts over. A strict one knows no quiet: the backend promised to say when it
    /// ends, and silence right after a wake (network, server, late timers) is not that.
    pub fn start(&self, ceiling: Duration, strict: bool) {
        let timer = self.end_after(ceiling, End::Ceiling);
        let before = self.0.run.replace(Some(Run {
            strict,
            messages: 0,
            quiet: None,
            _ceiling: timer,
        }));
        let again = before.is_some();
        (self.0.on_event)(CatchUpEvent::Started { strict, again });
    }

    /// Messages can arrive and be applied from here on (the first sync is done). Before that,
    /// silence means "still connecting".
    pub fn watch_for_quiet(&self) {
        if self.is_going() && !self.is_strict() {
            self.wait_for_quiet();
        }
    }

    pub fn message_arrived(&self) {
        let waiting = match self.0.run.borrow_mut().as_mut() {
            Some(run) => {
                run.messages += 1;
                run.quiet.is_some()
            }
            None => false,
        };
        if waiting {
            self.wait_for_quiet();
        }
    }

    pub fn finish(&self, why: End) {
        let Some(run) = self.0.run.take() else { return };
        (self.0.on_event)(CatchUpEvent::Ended {
            why,
            strict: run.strict,
            messages: run.messages,
        });
    }

    /// Ends without telling anyone.
    pub fn stop(&self) {
        self.0.run.take();
    }

    fn wait_for_quiet(&self) {
        let timer = self.end_after(QUIET, End::Quiet);
        if let Some(run) = self.0.run.borrow_mut().as_mut() {
            run.quiet = Some(timer);
        }
    }

    fn end_after(&self, delay: Duration, why: End) -> Timer {
        let inner = Rc::downgrade(&self.0);
        self.0.runtime.after(delay, move || {
            let Some(this) = inner.upgrade().map(Self) else {
                return;
            };
            if why == End::Quiet && (this.0.is_busy)() {
                this.wait_for_quiet();
            } else {
                this.finish(why);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::testing::TestRuntime;

    struct Fixture {
        time: TestRuntime,
        catch_up: CatchUp,
        busy: Rc<Cell<bool>>,
        events: Rc<RefCell<Vec<CatchUpEvent>>>,
    }

    impl Fixture {
        fn new() -> Self {
            let time = TestRuntime::starting_at(0);
            let busy = Rc::new(Cell::new(false));
            let events = Rc::new(RefCell::new(Vec::new()));
            let (is_busy, log) = (Rc::clone(&busy), Rc::clone(&events));
            let catch_up = CatchUp::new(
                time.runtime.clone(),
                move || is_busy.get(),
                move |event| log.borrow_mut().push(event),
            );
            Self {
                time,
                catch_up,
                busy,
                events,
            }
        }

        fn started() -> Self {
            let f = Self::new();
            f.catch_up.start(CEILING, false);
            f.catch_up.watch_for_quiet();
            f
        }

        fn pass(&mut self, ms: u64) {
            self.time.advance(Duration::from_millis(ms));
        }

        fn ends(&self) -> Vec<End> {
            let end = |e: &CatchUpEvent| match e {
                CatchUpEvent::Ended { why, .. } => Some(*why),
                CatchUpEvent::Started { .. } => None,
            };
            self.events.borrow().iter().filter_map(end).collect()
        }
    }

    #[test]
    fn the_backends_word_ends_it_and_no_timer_fires_later() {
        let mut f = Fixture::started();
        f.pass(500);
        f.catch_up.finish(End::CaughtUp);
        assert!(!f.catch_up.is_going());
        f.pass(30_000);
        assert_eq!(f.ends(), [End::CaughtUp]);
    }

    #[test]
    fn quiet_ends_it_and_messages_keep_it_going() {
        let mut f = Fixture::started();
        for _ in 0..5 {
            f.pass(1_000);
            f.catch_up.message_arrived();
        }
        f.pass(1_499);
        assert!(f.catch_up.is_going());
        f.pass(1);
        assert_eq!(f.ends(), [End::Quiet]);
        f.catch_up.message_arrived();
        assert!(!f.catch_up.is_going(), "a message does not start one");
    }

    #[test]
    fn silence_while_connecting_or_while_events_wait_is_not_quiet() {
        let mut f = Fixture::new();
        f.catch_up.start(CEILING, false);
        f.catch_up.message_arrived();
        f.pass(5_000);
        assert!(f.catch_up.is_going());
        f.busy.set(true);
        f.catch_up.watch_for_quiet();
        f.pass(5_000);
        assert!(f.catch_up.is_going());
        f.busy.set(false);
        f.pass(1_500);
        assert_eq!(f.ends(), [End::Quiet]);
    }

    #[test]
    fn the_ceiling_ends_it_however_many_messages_come() {
        let mut f = Fixture::started();
        for _ in 0..39 {
            f.pass(500);
            f.catch_up.message_arrived();
        }
        assert!(f.catch_up.is_going());
        f.busy.set(true);
        f.pass(500);
        assert_eq!(f.ends(), [End::Ceiling]);
    }

    #[test]
    fn a_strict_one_ends_only_by_word_or_ceiling_and_the_next_is_not_strict() {
        let mut f = Fixture::new();
        f.catch_up.start(CEILING, true);
        assert!(f.catch_up.is_strict());
        f.catch_up.watch_for_quiet();
        f.pass(19_999);
        assert!(f.catch_up.is_going());
        f.pass(1);
        f.catch_up.start(CEILING, false);
        assert!(!f.catch_up.is_strict());
        f.catch_up.watch_for_quiet();
        f.pass(1_500);
        assert_eq!(f.ends(), [End::Ceiling, End::Quiet]);
    }

    #[test]
    fn starting_over_forgets_the_earlier_timers() {
        let mut f = Fixture::started();
        f.pass(1_400);
        f.catch_up.start(SIGNALLED_CEILING, false);
        f.pass(119_999);
        assert!(f.catch_up.is_going());
        f.pass(1);
        assert_eq!(f.ends(), [End::Ceiling]);
    }

    #[test]
    fn each_run_reports_how_it_went_and_a_stopped_one_nothing() {
        let mut f = Fixture::started();
        f.catch_up.finish(End::CaughtUp);
        f.catch_up.finish(End::CaughtUp);
        f.catch_up.start(CEILING, true);
        f.catch_up.start(CEILING, true);
        f.catch_up.message_arrived();
        f.catch_up.stop();
        f.pass(30_000);
        let started = |strict, again| CatchUpEvent::Started { strict, again };
        let ended = CatchUpEvent::Ended {
            why: End::CaughtUp,
            strict: false,
            messages: 0,
        };
        assert_eq!(
            *f.events.borrow(),
            [
                started(false, false),
                ended,
                started(true, false),
                started(true, true)
            ]
        );
    }
}
