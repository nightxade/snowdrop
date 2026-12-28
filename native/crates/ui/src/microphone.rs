//! Records voice notes for the composer.

use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_channel::mpsc::unbounded;
use futures_util::StreamExt;
use futures_util::future::LocalBoxFuture;
use gtk::glib;
use snowdrop_player::{Input, NoRecording, RECORDED_RATE, Recording};
use snowdrop_view::compose::{Hears, Microphone, NotRecorded, Recorded, Tape};
use snowdrop_view::{Levels, loudness};

/// Samples in a level that is shown: there are about ten a second.
const BLOCK: usize = 4096;

/// The computer's own microphone, or a tone in its place.
#[derive(Clone, Copy, Debug)]
pub struct Recorder(pub Input);

/// What was heard so far.
#[derive(Default)]
struct Heard {
    levels: Levels,
    samples: u64,
    /// Not enough yet for a level.
    block: Vec<f32>,
}

struct Turning {
    recording: Recording,
    heard: Arc<Mutex<Heard>>,
    /// Hands on what the other thread hears.
    listening: Listening,
}

struct Listening(glib::JoinHandle<()>);

impl Drop for Listening {
    fn drop(&mut self) {
        self.0.abort();
    }
}

const fn why(error: NoRecording) -> NotRecorded {
    match error {
        NoRecording::Refused => NotRecorded::Refused,
        NoRecording::NoMicrophone => NotRecorded::NoMicrophone,
        NoRecording::Unsupported => NotRecorded::Unsupported,
        NoRecording::Failed => NotRecorded::Failed,
    }
}

fn length(samples: u64) -> Duration {
    #[allow(clippy::cast_precision_loss, reason = "a length of time")]
    Duration::from_secs_f64(samples as f64 / f64::from(RECORDED_RATE))
}

impl Heard {
    /// Calls `level` for each block that is full.
    fn take(&mut self, samples: &[f32], level: impl Fn(Hears)) {
        self.levels.push(samples);
        for sample in samples {
            self.samples += 1;
            self.block.push(*sample);
            if self.block.len() == BLOCK {
                level(Hears::Level(loudness(&self.block), length(self.samples)));
                self.block.clear();
            }
        }
    }
}

impl Microphone for Recorder {
    fn record(
        &self,
        hear: Box<dyn Fn(Hears)>,
    ) -> LocalBoxFuture<'static, Result<Box<dyn Tape>, NotRecorded>> {
        let input = self.0;
        Box::pin(async move {
            let heard = Arc::<Mutex<Heard>>::default();
            let (tell, mut told) = unbounded();
            let (into, breaks) = (Arc::clone(&heard), tell.clone());
            // Nobody listens any more once it is dropped.
            let start = Recording::start(
                input,
                move |samples| {
                    let mut heard = into.lock().unwrap_or_else(PoisonError::into_inner);
                    heard.take(samples, |level| drop(tell.unbounded_send(level)));
                },
                move || drop(breaks.unbounded_send(Hears::Broke)),
            );
            let recording = start.await.map_err(why)?;
            let hear = Rc::<dyn Fn(Hears)>::from(hear);
            let listening = Listening(glib::spawn_future_local(async move {
                while let Some(hears) = told.next().await {
                    hear(hears);
                }
            }));
            Ok(Box::new(Turning {
                recording,
                heard,
                listening,
            }) as Box<dyn Tape>)
        })
    }
}

impl Tape for Turning {
    fn finish(self: Box<Self>) -> LocalBoxFuture<'static, Result<Recorded, NotRecorded>> {
        Box::pin(async move {
            drop(self.listening);
            let mp3 = self.recording.finish().await.map_err(why)?;
            let heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(Recorded {
                mp3: mp3.into(),
                levels: heard.levels.finish(),
                length: length(heard.samples),
            })
        })
    }
}
