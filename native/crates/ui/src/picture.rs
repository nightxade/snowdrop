//! A picture from bytes. They are decoded on another thread, no larger than the picture is shown.

use std::cell::RefCell;
use std::thread;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::backend::Media;
use snowdrop_pictures::{Frame, Room, Unreadable, first, play};

use crate::background::in_background;
use crate::style::Mark;

/// The app's own drawings (the demo's). Nobody can send one: see `attachment_kind`.
const DRAWING: &str = "image/svg+xml";

/// Pictures are decoded for this many times the size they are drawn at, so that they stay sharp
/// at any zoom without being decoded again.
pub const SPARE: u32 = 2;

/// Its width and height in pixels.
pub type Size = (u32, u32);

pub struct Picture {
    pub root: gtk::Picture,
    work: RefCell<Option<glib::JoinHandle<()>>>,
}

impl Picture {
    pub fn new(fit: gtk::ContentFit) -> Self {
        let root = gtk::Picture::builder()
            .content_fit(fit)
            .can_shrink(true)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["image"])
            // What it is of is said by what it is on.
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        Self {
            root,
            work: RefCell::default(),
        }
    }

    /// Shows a picture once it is decoded; until then what was there stays. `shown` then gets its
    /// size, which can be more than there was room for, or nothing if it can't be decoded.
    pub fn show(&self, media: Media, room: Room, shown: impl FnOnce(Option<Size>) + 'static) {
        let picture = self.root.clone();
        let work = async move {
            let source = media.clone();
            // One that makes the decoder panic is no better than one it refuses.
            let opened = in_background(move || open(&source, room)).await;
            let Ok(Ok((texture, size, moves))) = opened else {
                shown(None);
                return;
            };
            picture.set_paintable(Some(&texture));
            picture.mark("shown", true);
            shown(Some(size));
            if moves {
                follow(&picture, media, room).await;
            }
        };
        self.stop();
        self.work.replace(Some(glib::spawn_future_local(work)));
    }

    /// Puts it in a place that has the size its look gives it. A picture alone asks for its own.
    pub fn placed(&self, class: &str) -> gtk::Overlay {
        let size = gtk::Box::builder().css_classes([class]).build();
        let place = gtk::Overlay::builder()
            .child(&size)
            .hexpand(false)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        place.add_overlay(&self.root);
        place
    }

    pub fn clear(&self) {
        self.stop();
        self.root.set_paintable(gdk::Paintable::NONE);
        self.root.mark("shown", false);
    }

    fn stop(&self) {
        if let Some(work) = self.work.take() {
            work.abort();
        }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn texture(frame: Frame) -> Option<gdk::Texture> {
    let size = i32::try_from(frame.width).ok();
    let (width, height) = size.zip(i32::try_from(frame.height).ok())?;
    let stride = usize::try_from(frame.width).ok()? * 4;
    let bytes = glib::Bytes::from_owned(frame.rgba);
    let format = gdk::MemoryFormat::R8g8b8a8;
    Some(gdk::MemoryTexture::new(width, height, format, &bytes, stride).upcast())
}

/// How large a picture is in pixels, if it can be shown.
pub async fn size_of(media: Media) -> Option<Size> {
    let looking = in_background(move || first(&media.bytes, Room::Within(1, 1)));
    looking.await.ok()?.ok().map(|first| first.size)
}

fn open(media: &Media, room: Room) -> Result<(gdk::Texture, Size, bool), Unreadable> {
    if media.content_type == DRAWING {
        let bytes = glib::Bytes::from(&media.bytes);
        let drawn = gdk::Texture::from_bytes(&bytes).map_err(|_| Unreadable)?;
        let size = [drawn.width(), drawn.height()].map(|side| u32::try_from(side).unwrap_or(1));
        return Ok((drawn, size.into(), false));
    }
    let first = first(&media.bytes, room)?;
    let (size, moves) = (first.size, first.moves);
    Ok((texture(first.frame).ok_or(Unreadable)?, size, moves))
}

/// Shows one frame after the other, for as long as the picture is there. While nobody can see it,
/// it stands still.
async fn follow(picture: &gtk::Picture, media: Media, room: Room) {
    // The decoder is never more than two frames ahead.
    let (mut give, mut frames) = futures_channel::mpsc::channel::<(Frame, Duration)>(1);
    let decoder = thread::Builder::new().name("moving picture".into());
    let decoding = decoder.spawn(move || {
        play(&media.bytes, room, |frame, stays| {
            futures_executor::block_on(give.send((frame, stays))).is_ok()
        });
    });
    if decoding.is_err() {
        return;
    }
    while let Some((frame, stays)) = frames.next().await {
        if let Some(texture) = texture(frame) {
            picture.set_paintable(Some(&texture));
        }
        until_mapped(picture).await;
        glib::timeout_future(stays).await;
    }
}

async fn until_mapped(widget: &gtk::Picture) {
    if widget.is_mapped() {
        return;
    }
    let (seen, wait) = futures_channel::oneshot::channel();
    let seen = RefCell::new(Some(seen));
    let id = widget.connect_map(move |_| {
        if let Some(seen) = seen.take() {
            // Nobody waits any more.
            let _ = seen.send(());
        }
    });
    let _ = wait.await;
    widget.disconnect(id);
}
