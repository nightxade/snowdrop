//! Listens to a sound without playing it, as fast as it can.

use std::sync::Arc;
use std::time::Duration;

use gst::prelude::*;
use gstreamer as gst;
use gstreamer_app::{AppSink, AppSrc};
use gtk::gio;

use crate::{NoPlayer, source};

/// A decoder that says nothing for this long has given up.
const PATIENCE: gst::ClockTime = gst::ClockTime::from_seconds(3);

/// What became of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub length: Option<Duration>,
    /// It was listened to until its end.
    pub whole: bool,
}

/// Hands every sample to `hear`, on another thread, if the sound is no longer than `longest`. A
/// small file can hold hours, so it stops there whatever the file says of itself.
pub async fn listen(
    bytes: Arc<[u8]>,
    longest: Duration,
    hear: impl FnMut(&[f32]) + Send + 'static,
) -> Result<Heard, NoPlayer> {
    let work = gio::spawn_blocking(move || listen_here(&bytes, longest, hear));
    work.await
        .unwrap_or_else(|_| Err(NoPlayer("it stopped".to_owned())))
}

/// Stops the pipeline wherever this ends.
pub(crate) struct Running(pub gst::Pipeline);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}

fn listen_here(
    bytes: &Arc<[u8]>,
    longest: Duration,
    mut hear: impl FnMut(&[f32]),
) -> Result<Heard, NoPlayer> {
    gst::init().map_err(|error| NoPlayer(error.to_string()))?;
    let form = "appsrc name=from ! decodebin ! audioconvert \
                ! audio/x-raw,format=F32LE,layout=interleaved ! appsink name=to sync=false";
    let made = gst::parse::launch(form).map_err(|error| NoPlayer(error.to_string()))?;
    let pipeline = made.downcast::<gst::Pipeline>();
    let running = Running(pipeline.map_err(|_| NoPlayer("no pipeline".to_owned()))?);
    let pipeline = &running.0;
    let part = |name| pipeline.by_name(name);
    let from = part("from").and_downcast::<AppSrc>();
    let to = part("to").and_downcast::<AppSink>();
    let (from, to) = from.zip(to).ok_or_else(|| NoPlayer("no ends".to_owned()))?;
    source::fill(&from, bytes);
    // Few at a time, or all of it would be in memory at once.
    to.set_max_buffers(4);

    let mut heard = Heard::default();
    if pipeline.set_state(gst::State::Paused).is_err() || to.try_pull_preroll(PATIENCE).is_none() {
        return Ok(heard);
    }
    let says = pipeline.query_duration::<gst::ClockTime>();
    heard.length = says.filter(|l| *l > gst::ClockTime::ZERO).map(Into::into);
    if heard.length.is_some_and(|length| length > longest)
        || pipeline.set_state(gst::State::Playing).is_err()
    {
        return Ok(heard);
    }
    let mut samples = Vec::new();
    let mut so_far = Duration::ZERO;
    while let Some(sample) = to.try_pull_sample(PATIENCE) {
        let (Some(buffer), Some(rate)) = (sample.buffer(), bytes_a_second(&sample)) else {
            return Ok(heard);
        };
        let Ok(bytes) = buffer.map_readable() else {
            return Ok(heard);
        };
        #[allow(clippy::cast_precision_loss, reason = "a length of time")]
        let long = Duration::from_secs_f64(bytes.len() as f64 / rate);
        so_far += long;
        if so_far > longest {
            return Ok(heard);
        }
        samples.clear();
        let (each, _) = bytes.as_chunks::<4>();
        samples.extend(each.iter().map(|sample| f32::from_le_bytes(*sample)));
        hear(&samples);
    }
    heard.whole = to.is_eos() && so_far > Duration::ZERO;
    if heard.whole {
        heard.length = Some(so_far);
    }
    Ok(heard)
}

fn bytes_a_second(sample: &gst::Sample) -> Option<f64> {
    let form = sample.caps()?.structure(0)?;
    let rate = f64::from(form.get::<i32>("rate").ok()?);
    let channels = f64::from(form.get::<i32>("channels").ok()?);
    Some(rate * channels * 4.0).filter(|rate| *rate > 0.0)
}
