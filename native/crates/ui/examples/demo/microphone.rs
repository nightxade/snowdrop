//! Microphones for journeys: one that gives none, and one that keeps to the clock of the demo.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use gtk::glib;
use snowdrop_core::Runtime;
use snowdrop_domain::ids::Millis;
use snowdrop_ui::{Recorder, RecordsFrom};
use snowdrop_view::compose::{Hears, Microphone, NotRecorded, Recorded, Tape};

/// It records nothing.
#[derive(Clone, Copy)]
pub enum Deaf {
    Refuses,
    /// The system asks the user, who does not say.
    NeverAnswers,
}

impl Microphone for Deaf {
    fn record(
        &self,
        _: Box<dyn Fn(Hears)>,
    ) -> LocalBoxFuture<'static, Result<Box<dyn Tape>, NotRecorded>> {
        match self {
            Self::Refuses => Box::pin(std::future::ready(Err(NotRecorded::Refused))),
            Self::NeverAnswers => Box::pin(std::future::pending()),
        }
    }
}

/// Really records a tone, which takes its own time. How long the recording is, is up to the clock:
/// on a slow computer no more of it than a journey asked for.
pub struct Timed(pub Runtime);

struct TimedTape {
    tape: Box<dyn Tape>,
    clock: Runtime,
    since: Millis,
    heard: Rc<Cell<Duration>>,
}

impl Microphone for Timed {
    fn record(
        &self,
        hear: Box<dyn Fn(Hears)>,
    ) -> LocalBoxFuture<'static, Result<Box<dyn Tape>, NotRecorded>> {
        let (clock, heard) = (self.0.clone(), Rc::new(Cell::default()));
        let so_far = Rc::clone(&heard);
        let recording = Recorder(RecordsFrom::Tone).record(Box::new(move |what| {
            if let Hears::Level(_, length) = what {
                so_far.set(length);
            }
            hear(what);
        }));
        Box::pin(async move {
            let tape = recording.await?;
            let since = clock.now();
            Ok(Box::new(TimedTape {
                tape,
                clock,
                since,
                heard,
            }) as Box<dyn Tape>)
        })
    }
}

impl Tape for TimedTape {
    fn finish(self: Box<Self>) -> LocalBoxFuture<'static, Result<Recorded, NotRecorded>> {
        let length = u64::try_from(self.clock.now() - self.since).unwrap_or(0);
        let length = Duration::from_millis(length);
        Box::pin(async move {
            while self.heard.get() < length {
                glib::timeout_future(Duration::from_millis(10)).await;
            }
            let recorded = self.tape.finish().await?;
            Ok(Recorded { length, ..recorded })
        })
    }
}
