//! Decodes pictures that strangers send: in Rust alone, within limits, and no larger than they are
//! shown. All of it is slow, and not for the thread the window is on.
//!
//! What a picture claims to be does not matter here. Its first bytes say what it is.

mod color;
mod portrait;
mod preview;

use std::fmt;
use std::io::Cursor;
use std::num::NonZeroU32;
use std::time::Duration;

use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::imageops::thumbnail;
use image::metadata::LoopCount;
use image::{
    AnimationDecoder, DynamicImage, Frames, ImageDecoder, ImageFormat, ImageResult, Limits,
    RgbaImage,
};

pub use portrait::portrait;
pub use preview::{Preview, preview};

/// The most memory one picture may take: more than a hundred million pixels.
const MAX_BYTES: u64 = 512 * 1024 * 1024;
/// A browser takes a frame that asks for less than this for one that says nothing.
const SHORTEST: Duration = Duration::from_millis(11);
const USUAL: Duration = Duration::from_millis(100);

/// It is no picture, one of a kind that is not known here, or too large.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a picture that can be shown")]
pub struct Unreadable;

/// The place a picture is for, in pixels. A larger one is made smaller, but never a small one
/// larger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    /// All of it is seen.
    Within(u32, u32),
    /// It fills the place, and what sticks out is cut off.
    Over(u32, u32),
    /// As large as it is.
    Any,
}

/// Four bytes for each pixel: red, green, blue, and how much it covers.
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl fmt::Debug for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Frame({}x{})", self.width, self.height)
    }
}

/// How a picture begins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct First {
    pub frame: Frame,
    /// Its width and height before it was made to fit.
    pub size: (u32, u32),
    /// There is more of it, for [`play`].
    pub moves: bool,
}

impl Room {
    fn size(self, (width, height): (u32, u32)) -> (u32, u32) {
        let (width, height) = (f64::from(width), f64::from(height));
        let scale = match self {
            Self::Any => 1.0,
            Self::Within(w, h) => (f64::from(w) / width).min(f64::from(h) / height),
            Self::Over(w, h) => (f64::from(w) / width).max(f64::from(h) / height),
        };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "no larger than it was"
        )]
        let side = |side: f64| (side * scale.min(1.0)).round().max(1.0) as u32;
        (side(width), side(height))
    }

    fn fit(self, picture: RgbaImage) -> Frame {
        let size = self.size(picture.dimensions());
        let picture = if size == picture.dimensions() {
            picture
        } else {
            thumbnail(&picture, size.0, size.1)
        };
        Frame {
            width: picture.width(),
            height: picture.height(),
            rgba: picture.into_raw(),
        }
    }
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_BYTES);
    limits
}

type Bytes<'a> = Cursor<&'a [u8]>;

/// The frames of a picture that has more than one, and how often they are shown.
fn frames(bytes: &[u8]) -> ImageResult<Option<(Frames<'_>, LoopCount)>> {
    fn of<'a>(decoder: impl AnimationDecoder<'a>) -> (Frames<'a>, LoopCount) {
        let times = decoder.loop_count();
        (decoder.into_frames(), times)
    }
    let source = Bytes::new(bytes);
    Ok(match image::guess_format(bytes)? {
        ImageFormat::Gif => {
            let moves = {
                let mut decoder = GifDecoder::new(source.clone())?;
                decoder.set_limits(limits())?;
                decoder.into_frames().take(2).flatten().count() == 2
            };
            let mut decoder = GifDecoder::new(source)?;
            decoder.set_limits(limits())?;
            moves.then(|| of(decoder))
        }
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(source)?;
            decoder.set_limits(limits())?;
            decoder.has_animation().then(|| of(decoder))
        }
        ImageFormat::Png => {
            let decoder = PngDecoder::with_limits(source, limits())?;
            if decoder.is_apng()? {
                Some(of(decoder.apng()?))
            } else {
                None
            }
        }
        _ => None,
    })
}

fn still(bytes: &[u8], room: Room) -> ImageResult<First> {
    let mut reader = image::ImageReader::new(Bytes::new(bytes)).with_guessed_format()?;
    reader.limits(limits());
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let profile = decoder.icc_profile()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    let size = (picture.width(), picture.height());
    let mut frame = room.fit(picture.into_rgba8());
    if let Some(profile) = profile {
        color::to_srgb(&mut frame.rgba, &profile);
    }
    Ok(First {
        frame,
        size,
        moves: false,
    })
}

/// The picture, or the first of its frames.
pub fn first(bytes: &[u8], room: Room) -> Result<First, Unreadable> {
    let moving = frames(bytes).map_err(|_| Unreadable)?;
    if let Some((mut frames, _)) = moving
        && let Some(Ok(frame)) = frames.next()
    {
        let frame = frame.into_buffer();
        return Ok(First {
            size: frame.dimensions(),
            frame: room.fit(frame),
            moves: true,
        });
    }
    still(bytes, room).map_err(|_| Unreadable)
}

/// Hands every frame to `show`, with how long it stays, as often as the picture says. It ends when
/// `show` answers that nobody looks any more. The last frame is the one to leave standing.
pub fn play(bytes: &[u8], room: Room, mut show: impl FnMut(Frame, Duration) -> bool) {
    let mut times: Option<NonZeroU32> = None;
    let mut round = 0;
    loop {
        let Ok(Some((frames, count))) = frames(bytes) else {
            return;
        };
        if let LoopCount::Finite(count) = count {
            times = Some(count);
        }
        let mut shown = false;
        // One that is cut off is played as far as it goes.
        for frame in frames.map_while(Result::ok) {
            let stays = Duration::from(frame.delay());
            let stays = if stays < SHORTEST { USUAL } else { stays };
            if !show(room.fit(frame.into_buffer()), stays) {
                return;
            }
            shown = true;
        }
        round += 1;
        if !shown || times.is_some_and(|times| round >= times.get()) {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
