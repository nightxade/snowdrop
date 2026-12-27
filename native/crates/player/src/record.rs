//! Records from the microphone into an MP3 that stays in memory.
//!
//! Mono at a constant 96 kbit/s: what Signal's own desktop app sends comes close to it, and with a
//! constant rate a player knows the length from the size.

use std::fmt;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use gst::prelude::*;
use gstreamer as gst;
use gstreamer_app::{AppSink, AppSinkCallbacks};
use gtk::gio;

use crate::listen::Running;

/// Samples a second, of what is recorded.
pub const RECORDED_RATE: u32 = 48_000;

/// A microphone that gives nothing for this long won't, and an encoder that is not done either.
const PATIENCE: Duration = Duration::from_secs(3);

/// Where the sound comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Input {
    /// The one the system has chosen.
    #[default]
    Microphone,
    /// A tone that is made here. For tests, which must not listen to anyone.
    Tone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoRecording {
    #[error("the system does not allow it")]
    Refused,
    #[error("there is no microphone")]
    NoMicrophone,
    #[error("a part of GStreamer that it needs is not there")]
    Unsupported,
    #[error("it failed")]
    Failed,
}

/// What the pipeline says, from threads of its own.
enum Says {
    Heard,
    Done,
    Failed(NoRecording),
}

/// A recording that goes on. Dropped, the microphone is off.
pub struct Recording {
    running: Running,
    mp3: Arc<Mutex<Vec<u8>>>,
    says: Receiver<Says>,
}

impl fmt::Debug for Recording {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Recording").finish_non_exhaustive()
    }
}

impl Recording {
    /// Turns the microphone on. `heard` gets every sample and `broke` is called if it stops by
    /// itself, both on another thread.
    pub async fn start(
        input: Input,
        heard: impl FnMut(&[f32]) + Send + 'static,
        broke: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, NoRecording> {
        // Whoever stops waiting drops what comes of it, and the microphone goes off.
        let work = gio::spawn_blocking(move || start_here(input, heard, broke));
        work.await.unwrap_or(Err(NoRecording::Failed))
    }

    /// Turns the microphone off, and gives what was recorded.
    pub async fn finish(self) -> Result<Vec<u8>, NoRecording> {
        let work = gio::spawn_blocking(move || {
            self.running.0.send_event(gst::event::Eos::new());
            loop {
                match self.says.recv_timeout(PATIENCE) {
                    Ok(Says::Heard) => {}
                    Ok(Says::Done) => break,
                    Ok(Says::Failed(why)) => return Err(why),
                    Err(_) => return Err(NoRecording::Failed),
                }
            }
            drop(self.running);
            Ok(std::mem::take(&mut *lock(&self.mp3)))
        });
        work.await.unwrap_or(Err(NoRecording::Failed))
    }
}

fn lock(mp3: &Mutex<Vec<u8>>) -> MutexGuard<'_, Vec<u8>> {
    mp3.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A list that can't be had is no reason not to try.
fn has_microphone() -> bool {
    let monitor = gst::DeviceMonitor::new();
    monitor.add_filter(Some("Audio/Source"), None);
    if monitor.start().is_err() {
        return true;
    }
    let is_there = !monitor.devices().is_empty();
    monitor.stop();
    is_there
}

fn start_here(
    input: Input,
    heard: impl FnMut(&[f32]) + Send + 'static,
    broke: impl Fn() + Send + Sync + 'static,
) -> Result<Recording, NoRecording> {
    gst::init().map_err(|_| NoRecording::Unsupported)?;
    let source = match input {
        Input::Microphone if !has_microphone() => return Err(NoRecording::NoMicrophone),
        Input::Microphone => "autoaudiosrc",
        Input::Tone => "audiotestsrc is-live=true volume=0.3",
    };
    let form = format!(
        "{source} ! queue ! audioconvert ! audioresample \
         ! audio/x-raw,format=F32LE,layout=interleaved,channels=1,rate={RECORDED_RATE} \
         ! identity name=heard ! audioconvert \
         ! lamemp3enc target=bitrate cbr=true bitrate=96 mono=true ! appsink name=to sync=false"
    );
    let made = gst::parse::launch(&form).map_err(|error| {
        log::error!("nothing can be recorded here: {error}");
        NoRecording::Unsupported
    })?;
    let pipeline = made.downcast::<gst::Pipeline>();
    let running = Running(pipeline.map_err(|_| NoRecording::Unsupported)?);
    let pipeline = &running.0;

    let (tell, says) = channel();
    let mp3 = Arc::<Mutex<Vec<u8>>>::default();
    hear(pipeline, tell.clone(), heard).ok_or(NoRecording::Unsupported)?;
    keep(pipeline, tell.clone(), Arc::clone(&mp3)).ok_or(NoRecording::Unsupported)?;
    let bus = pipeline.bus().ok_or(NoRecording::Unsupported)?;
    bus.set_sync_handler(move |_, message| {
        if let Some(why) = problem(message) {
            let _ = tell.send(Says::Failed(why));
            broke();
        }
        gst::BusSyncReply::Drop
    });

    let begun = pipeline.set_state(gst::State::Playing);
    match says.recv_timeout(PATIENCE) {
        Ok(Says::Heard) => Ok(Recording { running, mp3, says }),
        Ok(Says::Failed(why)) => Err(why),
        Ok(Says::Done) | Err(_) => {
            log::warn!("the microphone gives nothing: {begun:?}");
            Err(NoRecording::Failed)
        }
    }
}

/// Hands over the samples on their way to the encoder.
fn hear(
    pipeline: &gst::Pipeline,
    tell: Sender<Says>,
    mut heard: impl FnMut(&[f32]) + Send + 'static,
) -> Option<()> {
    let pad = pipeline.by_name("heard")?.static_pad("src")?;
    let (mut samples, mut first) = (Vec::new(), Some(tell));
    // Asked for by one thread at a time, but GStreamer does not know that.
    let listen = Mutex::new(move |bytes: &[u8]| {
        samples.clear();
        let (each, _) = bytes.as_chunks::<4>();
        samples.extend(each.iter().map(|sample| f32::from_le_bytes(*sample)));
        heard(&samples);
        if let Some(tell) = first.take() {
            let _ = tell.send(Says::Heard);
        }
    });
    pad.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
        let bytes = info.buffer().and_then(|buffer| buffer.map_readable().ok());
        if let Some(bytes) = bytes {
            listen.lock().unwrap_or_else(PoisonError::into_inner)(&bytes);
        }
        gst::PadProbeReturn::Ok
    })?;
    Some(())
}

/// Collects the MP3.
fn keep(pipeline: &gst::Pipeline, tell: Sender<Says>, mp3: Arc<Mutex<Vec<u8>>>) -> Option<()> {
    let to = pipeline.by_name("to").and_downcast::<AppSink>()?;
    let take = move |to: &AppSink| {
        let sample = to.pull_sample().map_err(|_| gst::FlowError::Eos)?;
        let bytes = sample
            .buffer()
            .and_then(|buffer| buffer.map_readable().ok());
        lock(&mp3).extend_from_slice(&bytes.ok_or(gst::FlowError::Error)?);
        Ok(gst::FlowSuccess::Ok)
    };
    let done = move |_: &AppSink| {
        let _ = tell.send(Says::Done);
    };
    to.set_callbacks(
        AppSinkCallbacks::builder()
            .new_sample(take)
            .eos(done)
            .build(),
    );
    Some(())
}

/// Why it can't go on, if the message says so.
fn problem(message: &gst::Message) -> Option<NoRecording> {
    use gst::MessageView;
    let kind = |error: &glib::Error| match error.kind::<gst::ResourceError>() {
        Some(gst::ResourceError::NotAuthorized) => NoRecording::Refused,
        Some(gst::ResourceError::NotFound) => NoRecording::NoMicrophone,
        _ => NoRecording::Failed,
    };
    match message.view() {
        MessageView::Error(error) => {
            log::warn!("a recording failed: {}", error.error().domain().as_str());
            Some(kind(&error.error()))
        }
        // It goes on with silence where it finds nothing to record from.
        MessageView::Warning(warning) => {
            Some(kind(&warning.error())).filter(|why| *why == NoRecording::NoMicrophone)
        }
        _ => None,
    }
}
