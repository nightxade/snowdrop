//! The first picture of a video, to stand for it.

use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gdk, graphene};

use crate::{NoPlayer, Output, Phase, Player, ready};

/// The first picture, or nothing if there is none to be had. The video is closed after that: one
/// that is open takes decoders and threads.
pub async fn first_picture(bytes: Arc<[u8]>) -> Result<Option<gdk::Paintable>, NoPlayer> {
    ready().await?;
    let (news, mut heard) = futures_channel::mpsc::unbounded::<()>();
    let news = Rc::new(news);
    let tell = || {
        let news = Rc::clone(&news);
        move || {
            // Nobody waits any more once it is found.
            let _ = news.unbounded_send(());
        }
    };
    let (player, picture) = Player::video(bytes, Output::Nowhere, tell())?;
    let drawn = tell();
    picture.connect_invalidate_contents(move |_| drawn());
    loop {
        if player.status().phase == Phase::Failed {
            return Ok(None);
        }
        if picture.intrinsic_width() > 0 {
            return Ok(copy(&picture));
        }
        futures_util::StreamExt::next(&mut heard).await;
    }
}

/// What it shows now, for good.
fn copy(picture: &gdk::Paintable) -> Option<gdk::Paintable> {
    let size = (picture.intrinsic_width(), picture.intrinsic_height());
    let snapshot = gtk::Snapshot::new();
    picture.snapshot(&snapshot, f64::from(size.0), f64::from(size.1));
    #[allow(clippy::cast_precision_loss, reason = "a size on a screen")]
    let size = graphene::Size::new(size.0 as f32, size.1 as f32);
    snapshot.to_paintable(Some(&size))
}
