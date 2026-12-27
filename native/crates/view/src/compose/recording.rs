//! Recording a voice note. The microphone is on from when the user asks for it until the
//! recording is sent, kept or thrown away, or until the user goes to another chat.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use snowdrop_core::{Emitter, Runtime, Store, Task};
use snowdrop_domain::attachments::VOICE_NOTE_MAX_SECONDS;
use snowdrop_domain::ids::Millis;

use crate::voice::Wave;

/// A shorter recording was a slip of the hand.
const SHORTEST: Duration = Duration::from_secs(1);
const LONGEST: Duration = Duration::from_secs(VOICE_NOTE_MAX_SECONDS as u64);
/// How many levels are kept, which is more than fit in any composer.
const LEVELS: usize = 120;

/// Records what is said.
pub trait Microphone {
    /// Turns the microphone on. `hear` is called with what it hears, once the answer is there.
    fn record(
        &self,
        hear: Box<dyn Fn(Hears)>,
    ) -> LocalBoxFuture<'static, Result<Box<dyn Tape>, NotRecorded>>;
}

/// A recording that goes on. Dropped, the microphone is off.
pub trait Tape {
    /// Turns the microphone off. The answer is the recording.
    fn finish(self: Box<Self>) -> LocalBoxFuture<'static, Result<Recorded, NotRecorded>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hears {
    /// How loud it was just now, from 0 to 255, and how long the recording is by now.
    Level(u8, Duration),
    /// It stopped by itself.
    Broke,
}

/// A finished recording, as an MP3.
#[derive(Clone)]
pub struct Recorded {
    pub mp3: Arc<[u8]>,
    pub levels: Vec<u8>,
    pub length: Duration,
}

impl fmt::Debug for Recorded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Recorded").finish_non_exhaustive()
    }
}

impl Recorded {
    pub(super) fn wave(&self) -> Wave {
        Wave {
            levels: self.levels.clone(),
            length: Some(self.length),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotRecorded {
    Refused,
    NoMicrophone,
    Unsupported,
    Failed,
}

impl NotRecorded {
    pub(super) const fn says(self) -> &'static str {
        match self {
            Self::Refused => {
                "Snowdrop can't use the microphone. Allow it in your system's sound or privacy \
                 settings, then try again."
            }
            Self::NoMicrophone => "No microphone found. Connect one and try again.",
            Self::Unsupported => "Voice messages can't be recorded here.",
            Self::Failed => "The voice recorder stopped working. Try again.",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Starting,
    Recording,
    Finishing,
}

/// The recording as it is shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recording {
    pub phase: Phase,
    /// How loud it was lately, the last one now.
    pub levels: Vec<u8>,
    /// When it began.
    pub since: Option<Millis>,
}

/// What becomes of a finished recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Send,
    /// It waits in the composer, to be listened to.
    Keep,
}

#[derive(Clone, Debug)]
pub(super) enum Ended {
    Recorded(Recorded, Outcome),
    /// Kept, for it is as long as it may be.
    Full(Recorded),
    Failed(NotRecorded),
}

pub(super) struct Recorder(Rc<Inner>);

struct Inner {
    runtime: Runtime,
    microphone: Rc<dyn Microphone>,
    now: Store<Recording>,
    ended: Emitter<Ended>,
    tape: RefCell<Option<Box<dyn Tape>>>,
    /// It starts or finishes.
    work: RefCell<Option<Task>>,
}

impl Recorder {
    pub fn new(runtime: Runtime, microphone: Rc<dyn Microphone>) -> Self {
        Self(Rc::new(Inner {
            runtime,
            microphone,
            now: Store::default(),
            ended: Emitter::default(),
            tape: RefCell::default(),
            work: RefCell::default(),
        }))
    }

    pub fn now(&self) -> &Store<Recording> {
        &self.0.now
    }

    pub fn ended(&self) -> &Emitter<Ended> {
        &self.0.ended
    }

    pub fn is_idle(&self) -> bool {
        self.0.phase() == Phase::Idle
    }

    pub fn start(&self) {
        if !self.is_idle() {
            return;
        }
        let this = Rc::downgrade(&self.0);
        let hear = Box::new(move |hears| {
            if let Some(this) = this.upgrade() {
                this.hear(hears);
            }
        });
        self.0.now.update(|now| now.phase = Phase::Starting);
        let (this, tape) = (Rc::downgrade(&self.0), self.0.microphone.record(hear));
        let work = async move {
            let tape = tape.await;
            let Some(this) = this.upgrade() else { return };
            match tape {
                Ok(tape) => {
                    this.tape.replace(Some(tape));
                    let since = this.runtime.now();
                    this.now.update(|now| {
                        now.phase = Phase::Recording;
                        now.since = Some(since);
                    });
                }
                Err(why) => this.end(Some(Ended::Failed(why))),
            }
        };
        self.0.work.replace(Some(self.0.runtime.spawn(work)));
    }

    pub fn finish(&self, outcome: Outcome) {
        let ends = move |recorded| Ended::Recorded(recorded, outcome);
        self.0.finish(ends);
    }

    /// Throws it away.
    pub fn cancel(&self) {
        if !self.is_idle() {
            let work = self.0.work.take();
            drop(work);
            self.0.end(None);
        }
    }
}

impl Inner {
    fn phase(&self) -> Phase {
        self.now.get().phase
    }

    fn hear(self: &Rc<Self>, hears: Hears) {
        if self.phase() != Phase::Recording {
            return;
        }
        match hears {
            Hears::Level(level, length) => {
                self.now.update(|now| {
                    if now.levels.len() == LEVELS {
                        now.levels.remove(0);
                    }
                    now.levels.push(level);
                });
                if length >= LONGEST {
                    self.finish(Ended::Full);
                }
            }
            Hears::Broke => self.end(Some(Ended::Failed(NotRecorded::Failed))),
        }
    }

    fn finish(self: &Rc<Self>, ends: impl FnOnce(Recorded) -> Ended + 'static) {
        if self.phase() != Phase::Recording {
            return;
        }
        let Some(tape) = self.tape.take() else { return };
        self.now.update(|now| now.phase = Phase::Finishing);
        let (this, recorded) = (Rc::downgrade(self), tape.finish());
        let work = async move {
            let recorded = recorded.await;
            let Some(this) = this.upgrade() else { return };
            this.end(match recorded {
                Ok(recorded) if recorded.length < SHORTEST => None,
                Ok(recorded) => Some(ends(recorded)),
                Err(why) => Some(Ended::Failed(why)),
            });
        };
        self.work.replace(Some(self.runtime.spawn(work)));
    }

    fn end(&self, ended: Option<Ended>) {
        // Outside of the borrow: that turns the microphone off.
        let tape = self.tape.take();
        drop(tape);
        // First, so that whoever sees that it is over finds what came of it.
        if let Some(ended) = ended {
            self.ended.emit(&ended);
        }
        self.now.update(|now| *now = Recording::default());
    }
}
