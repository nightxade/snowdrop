//! The small copies that are kept of the pictures the user sends.

use std::rc::Rc;

use futures_util::FutureExt;
use gtk::gdk;
use gtk::prelude::*;
use snowdrop_core::backend::Media;
use snowdrop_core::data_url;
use snowdrop_desktop::Worker;
use snowdrop_pictures::preview;
use snowdrop_signal_cli::{Thumbnail, Thumbnailer};

/// How large a picture is at most in a chat, before the screen's scale.
const SHOWN: f64 = 400.0;
const SMALLEST: f64 = 512.0;
/// Any larger and it is no small copy.
const LARGEST: f64 = 1600.0;

/// How large a copy has to be to look sharp on a screen of this scale.
fn side(scale: f64) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "between the smallest and the largest"
    )]
    let side = (SHOWN * scale).ceil().clamp(SMALLEST, LARGEST) as u32;
    side
}

/// That of the finest screen: the window can go there.
fn scale() -> f64 {
    let monitors = gdk::Display::default().map(|display| display.monitors());
    let monitors = monitors.iter().flat_map(|all| all.iter::<gdk::Monitor>());
    let scales = monitors.flatten().map(|monitor| monitor.scale());
    scales.fold(1.0, f64::max)
}

pub fn thumbnailer(worker: &Worker) -> Thumbnailer {
    let worker = worker.clone();
    Rc::new(move |media: Media| {
        let side = side(scale());
        let made = worker.block(move || {
            let small = preview(&media.bytes, side).ok()?;
            let (width, height) = small.size;
            let url = data_url::encode(&Media {
                content_type: small.content_type.to_owned(),
                bytes: small.bytes.into(),
            });
            Some(Thumbnail { url, width, height })
        });
        made.boxed_local()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_sharp_on_the_screen_and_never_huge() {
        assert_eq!(side(1.0), 512);
        assert_eq!(side(1.5), 600);
        assert_eq!(side(2.0), 800);
        assert_eq!(side(9.0), 1600);
    }
}
