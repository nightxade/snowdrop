//! Gives a player its bytes from memory, from wherever it asks for them.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gst::prelude::*;
use gstreamer as gst;
use gstreamer_app::{AppSrc, AppSrcCallbacks, AppStreamType};

/// The most that is handed over at once.
const PIECE: usize = 256 * 1024;

/// A part of the bytes. It shares them.
struct Piece {
    all: Arc<[u8]>,
    from: usize,
    to: usize,
}

impl AsRef<[u8]> for Piece {
    fn as_ref(&self) -> &[u8] {
        &self.all[self.from..self.to]
    }
}

pub fn feed(playbin: &gst::Element, bytes: Arc<[u8]>) {
    playbin.set_property("uri", "appsrc://");
    playbin.connect("source-setup", false, move |values| {
        let source = values.get(1)?.get::<AppSrc>().ok()?;
        fill(&source, &bytes);
        None
    });
}

pub fn fill(source: &AppSrc, bytes: &Arc<[u8]>) {
    source.set_stream_type(AppStreamType::RandomAccess);
    source.set_format(gst::Format::Bytes);
    source.set_size(i64::try_from(bytes.len()).unwrap_or(-1));
    source.set_callbacks(callbacks(bytes));
}

fn callbacks(bytes: &Arc<[u8]>) -> AppSrcCallbacks {
    // GStreamer never asks for bytes and for another place at the same time.
    let next = Arc::new(AtomicUsize::new(0));
    let (all, at) = (Arc::clone(bytes), Arc::clone(&next));
    let give = move |source: &AppSrc, _: u32| {
        let from = at.load(Ordering::Acquire).min(all.len());
        let to = all.len().min(from + PIECE);
        // That nobody wants it any more is no fault.
        if from == to {
            let _ = source.end_of_stream();
            return;
        }
        at.store(to, Ordering::Release);
        let mut buffer = gst::Buffer::from_slice(Piece {
            all: Arc::clone(&all),
            from,
            to,
        });
        if let Some(buffer) = buffer.get_mut() {
            buffer.set_offset(from as u64);
        }
        let _ = source.push_buffer(buffer);
    };
    let go_to = move |_: &AppSrc, place: u64| {
        let Ok(place) = usize::try_from(place) else {
            return false;
        };
        next.store(place, Ordering::Release);
        true
    };
    AppSrcCallbacks::builder()
        .need_data(give)
        .seek_data(go_to)
        .build()
}
