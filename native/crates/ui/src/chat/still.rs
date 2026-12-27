//! What a picture or a video of a message looks like among others: the picture, or the first one
//! of the video.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::glib;
use snowdrop_core::backend::Media;
use snowdrop_pictures::Room;
use snowdrop_player::first_picture;

use crate::picture::Picture;

pub struct Still {
    picture: Picture,
    is_video: bool,
    /// What it was made from, so that it is not made again.
    made_from: Rc<Cell<Option<*const u8>>>,
    /// Until there is a picture of the video.
    work: RefCell<Option<glib::JoinHandle<()>>>,
}

impl Still {
    pub fn new(fit: gtk::ContentFit, is_video: bool) -> Self {
        Self {
            picture: Picture::new(fit),
            is_video,
            made_from: Rc::default(),
            work: RefCell::default(),
        }
    }

    pub fn root(&self) -> &gtk::Picture {
        &self.picture.root
    }

    /// Says whether this is another than before. `shown` hears then whether it can be seen.
    pub fn show(&self, media: Media, room: Room, shown: impl FnOnce(bool) + 'static) -> bool {
        let made_from = Some(media.bytes.as_ptr());
        if self.made_from.replace(made_from) == made_from {
            return false;
        }
        self.stop();
        let is_of = Rc::clone(&self.made_from);
        let done = move |is_seen: bool| {
            if !is_seen {
                is_of.take();
            }
            shown(is_seen);
        };
        if !self.is_video {
            self.picture
                .show(media, room, move |size| done(size.is_some()));
            return true;
        }
        let picture = self.picture.root.clone();
        let work = async move {
            let found = match first_picture(media.bytes).await {
                Ok(found) => found,
                Err(error) => {
                    log::error!("{error}");
                    None
                }
            };
            if let Some(found) = &found {
                picture.set_paintable(Some(found));
            }
            done(found.is_some());
        };
        self.work.replace(Some(glib::spawn_future_local(work)));
        true
    }

    pub fn clear(&self) {
        self.made_from.take();
        self.stop();
        self.picture.clear();
    }

    fn stop(&self) {
        if let Some(work) = self.work.take() {
            work.abort();
        }
    }
}

impl Drop for Still {
    fn drop(&mut self) {
        self.stop();
    }
}
