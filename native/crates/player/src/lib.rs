//! Plays sounds and videos that are in memory, and are never written anywhere, and records.
//!
//! The formats are those of the GStreamer that is installed. Everything here belongs on the thread
//! the window is on; GStreamer works on threads of its own.

mod listen;
mod record;
mod source;
mod still;

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gst::prelude::*;
use gstreamer as gst;
use gtk::{gdk, gio};

pub use listen::{Heard, listen};
pub use record::{Input, NoRecording, RECORDED_RATE, Recording};
pub use still::first_picture;

/// Where the sound goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Output {
    #[default]
    Speakers,
    /// It is played in time, and nobody hears it. For tests.
    Nowhere,
}

/// GStreamer is not there, or a part of it that everything needs.
#[derive(Debug, thiserror::Error)]
#[error("nothing can be played here: {0}")]
pub struct NoPlayer(String);

impl From<glib::BoolError> for NoPlayer {
    fn from(error: glib::BoolError) -> Self {
        Self(error.message.into_owned())
    }
}

/// How far a player got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// It looks at what it was given. What it is told meanwhile it does later.
    #[default]
    Opening,
    /// There is something to see or to hear.
    Ready,
    /// It can't be played, or no further.
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub phase: Phase,
    /// Whether it plays, or will once it is ready.
    pub playing: bool,
    /// It came to its end, and starts over when it is played again.
    pub ended: bool,
}

/// One sound or video. Dropped, it stops.
pub struct Player(Rc<Inner>);

struct Inner {
    playbin: gst::Element,
    status: Cell<Status>,
    /// The place to go to once it can. Only the last one asked for counts.
    target: Cell<Option<Duration>>,
    /// Where it is on its way to, and how fast it is to go on from there.
    sent: Cell<Option<(Duration, f64)>>,
    speed: Cell<f64>,
    /// A video without anything to see is none.
    needs_picture: bool,
    changed: Box<dyn Fn()>,
    watch: RefCell<Option<gst::bus::BusWatchGuard>>,
}

impl fmt::Debug for Player {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Player").field(&self.0.status.get()).finish()
    }
}

/// To await before the first player is made. The first time on a computer GStreamer looks through
/// all of its parts, for a second or more; this does it on another thread.
pub async fn ready() -> Result<(), NoPlayer> {
    let begun = gio::spawn_blocking(gst::init).await;
    match begun {
        Ok(begun) => begun.map_err(|error| NoPlayer(error.to_string())),
        Err(_) => Err(NoPlayer("it stopped".to_owned())),
    }
}

fn clock_time(time: Duration) -> gst::ClockTime {
    gst::ClockTime::try_from(time).unwrap_or(gst::ClockTime::MAX)
}

impl Player {
    /// A sound. It waits for [`Player::play`]. `changed` is called when its status is another, not
    /// for what is done here.
    pub fn sound(
        bytes: Arc<[u8]>,
        output: Output,
        changed: impl Fn() + 'static,
    ) -> Result<Self, NoPlayer> {
        Self::new(bytes, output, None, changed)
    }

    /// A video, and where its picture is to be seen.
    pub fn video(
        bytes: Arc<[u8]>,
        output: Output,
        changed: impl Fn() + 'static,
    ) -> Result<(Self, gdk::Paintable), NoPlayer> {
        gst::init().map_err(|error| NoPlayer(error.to_string()))?;
        gstgtk4::plugin_register_static()?;
        let sink = gst::ElementFactory::make("gtk4paintablesink").build()?;
        let picture = sink.property::<gdk::Paintable>("paintable");
        let player = Self::new(bytes, output, Some(&sink), changed)?;
        Ok((player, picture))
    }

    fn new(
        bytes: Arc<[u8]>,
        output: Output,
        picture: Option<&gst::Element>,
        changed: impl Fn() + 'static,
    ) -> Result<Self, NoPlayer> {
        gst::init().map_err(|error| NoPlayer(error.to_string()))?;
        let playbin = gst::ElementFactory::make("playbin3").build()?;
        // Neither subtitles nor drawings to a sound.
        let flags = if picture.is_some() {
            "video+audio+soft-volume+deinterlace"
        } else {
            "audio+soft-volume"
        };
        playbin.set_property_from_str("flags", flags);
        if let Some(picture) = picture {
            playbin.set_property("video-sink", picture);
        }
        if output == Output::Nowhere {
            let nowhere = gst::ElementFactory::make("fakesink")
                .property("sync", true)
                .build()?;
            playbin.set_property("audio-sink", nowhere);
        }
        source::feed(&playbin, bytes);

        let inner = Rc::new(Inner {
            playbin,
            status: Cell::default(),
            target: Cell::default(),
            sent: Cell::default(),
            speed: Cell::new(1.0),
            needs_picture: picture.is_some(),
            changed: Box::new(changed),
            watch: RefCell::default(),
        });
        let bus = inner.playbin.bus();
        let this = Rc::downgrade(&inner);
        let watch = bus.map(|bus| {
            bus.add_watch_local(move |_, message| {
                if let Some(this) = this.upgrade() {
                    this.hear(message);
                }
                glib::ControlFlow::Continue
            })
        });
        inner.watch.replace(watch.transpose()?);
        inner.set_state(gst::State::Paused);
        Ok(Self(inner))
    }

    pub fn status(&self) -> Status {
        self.0.status.get()
    }

    pub fn play(&self) {
        let this = &self.0;
        let status = this.status.get();
        if status.phase == Phase::Failed {
            return;
        }
        if status.ended {
            this.seek(Duration::ZERO);
        }
        this.status.set(Status {
            playing: true,
            ended: false,
            ..status
        });
        // One that is being opened starts by itself then.
        if status.phase == Phase::Ready {
            this.set_state(gst::State::Playing);
        }
    }

    pub fn pause(&self) {
        let this = &self.0;
        let status = this.status.get();
        this.status.set(Status {
            playing: false,
            ..status
        });
        if status.phase == Phase::Ready {
            this.set_state(gst::State::Paused);
        }
    }

    pub fn seek(&self, to: Duration) {
        let this = &self.0;
        let status = this.status.get();
        this.status.set(Status {
            ended: false,
            ..status
        });
        this.seek(to);
    }

    /// Where it is, and for a moment after [`Player::seek`] where it will be.
    pub fn position(&self) -> Duration {
        let this = &self.0;
        if let Some(target) = this.target.get() {
            return target;
        }
        let position = this.playbin.query_position::<gst::ClockTime>();
        position.unwrap_or_default().into()
    }

    pub fn duration(&self) -> Option<Duration> {
        let duration = self.0.playbin.query_duration::<gst::ClockTime>()?;
        (duration > gst::ClockTime::ZERO).then(|| duration.into())
    }

    /// How much faster than usual, with voices as high as they are.
    pub fn set_speed(&self, speed: f64) {
        let this = &self.0;
        if (this.speed.replace(speed) - speed).abs() > f64::EPSILON {
            let here = self.position();
            this.seek(here);
        }
    }

    /// From 0 to 1, as it is heard.
    pub fn set_volume(&self, volume: f64) {
        // Ears hear steps, not differences.
        let volume = volume.clamp(0.0, 1.0).powi(3);
        self.0.playbin.set_property("volume", volume);
    }

    pub fn set_muted(&self, muted: bool) {
        self.0.playbin.set_property("mute", muted);
    }
}

impl Inner {
    fn set_state(&self, state: gst::State) {
        // Why it failed comes as a message.
        if self.playbin.set_state(state).is_err() {
            log::warn!("a player refused to be {state:?}");
        }
    }

    fn update(&self, change: impl FnOnce(&mut Status)) {
        let before = self.status.get();
        let mut status = before;
        change(&mut status);
        self.status.set(status);
        if status != before {
            (self.changed)();
        }
    }

    fn seek(&self, to: Duration) {
        self.target.set(Some(to));
        self.seek_on();
    }

    /// One at a time: a slider asks for many.
    fn seek_on(&self) {
        let Some(target) = self.target.get() else {
            return;
        };
        if self.status.get().phase != Phase::Ready || self.sent.get().is_some() {
            return;
        }
        let speed = self.speed.get();
        self.sent.set(Some((target, speed)));
        let sent = self.playbin.seek(
            speed,
            gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
            gst::SeekType::Set,
            clock_time(target),
            gst::SeekType::None,
            gst::ClockTime::NONE,
        );
        if sent.is_err() {
            self.sent.set(None);
            self.target.set(None);
        }
    }

    fn hear(&self, message: &gst::Message) {
        use gst::MessageView;
        match message.view() {
            // It stands where it was sent, with its picture.
            MessageView::AsyncDone(_) => self.is_there(),
            MessageView::Eos(_) => {
                self.set_state(gst::State::Paused);
                self.update(|status| {
                    status.playing = false;
                    status.ended = true;
                });
            }
            // Its words can name what is in the file.
            MessageView::Error(error) => self.fail(error.error().domain().as_str()),
            MessageView::StreamCollection(found) if self.needs_picture => {
                let is_video =
                    |stream: gst::Stream| stream.stream_type().contains(gst::StreamType::VIDEO);
                if !found.stream_collection().iter().any(is_video) {
                    self.fail("no picture");
                }
            }
            MessageView::Element(element) if self.needs_picture => {
                if element.structure().is_some_and(is_missing_decoder) {
                    self.fail("no decoder");
                }
            }
            _ => {}
        }
    }

    fn fail(&self, why: &str) {
        log::warn!("a player failed: {why}");
        self.set_state(gst::State::Null);
        self.update(|status| {
            status.phase = Phase::Failed;
            status.playing = false;
        });
    }

    fn is_there(&self) {
        let speed = self.speed.get();
        if self.status.get().phase == Phase::Opening {
            self.update(|status| status.phase = Phase::Ready);
            if self.status.get().playing {
                self.set_state(gst::State::Playing);
            }
            // What it was told meanwhile.
            let is_usual = (speed - 1.0).abs() < f64::EPSILON;
            if !is_usual && self.target.get().is_none() {
                self.target.set(Some(Duration::ZERO));
            }
        } else if let Some((place, at)) = self.sent.take()
            && self.target.get() == Some(place)
            && (at - speed).abs() < f64::EPSILON
        {
            self.target.set(None);
        }
        self.seek_on();
    }
}

/// Nothing that is installed knows the kind of video.
fn is_missing_decoder(message: &gst::StructureRef) -> bool {
    let kind = message.get::<&str>("type");
    let of_video = message.get::<gst::Caps>("detail").is_ok_and(|caps| {
        let first = caps.structure(0);
        first.is_some_and(|kind| kind.name().starts_with("video/"))
    });
    message.name() == "missing-plugin" && kind == Ok("decoder") && of_video
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.set_state(gst::State::Null);
    }
}
