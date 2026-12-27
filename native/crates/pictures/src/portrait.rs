//! A picture that stands for the user or for a group, as it is sent.

use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, ImageEncoder};

use crate::{Frame, Room, Unreadable, first};

/// How wide and high it is at most, in pixels.
const SIDE: u32 = 512;
/// A picture any smaller is a mistake.
const SMALLEST: u32 = 2;
/// Browsers save with it too, unless they are asked for another one.
const QUALITY: u8 = 92;

/// The largest square in the middle of a picture, as a JPEG. What was see-through is white in it.
pub fn portrait(bytes: &[u8]) -> Result<Vec<u8>, Unreadable> {
    let picture = first(bytes, Room::Over(SIDE, SIDE))?;
    if picture.size.0.min(picture.size.1) < SMALLEST {
        return Err(Unreadable);
    }
    let Frame {
        width,
        height,
        rgba,
    } = picture.frame;
    let side = width.min(height);
    let (left, top) = ((width - side) / 2, (height - side) / 2);
    let mut rgb = Vec::with_capacity(side as usize * side as usize * 3);
    let rows = rgba.chunks_exact(width as usize * 4);
    for row in rows.skip(top as usize).take(side as usize) {
        for pixel in row.chunks_exact(4).skip(left as usize).take(side as usize) {
            let covers = u16::from(pixel[3]);
            rgb.extend(pixel[..3].iter().map(|&part| {
                let mixed = (u16::from(part) * covers + 255 * (255 - covers) + 127) / 255;
                u8::try_from(mixed).unwrap_or(u8::MAX)
            }));
        }
    }
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, QUALITY)
        .write_image(&rgb, side, side, ExtendedColorType::Rgb8)
        .map_err(|_| Unreadable)?;
    Ok(jpeg)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::{ImageFormat, Rgba, RgbaImage};

    use super::*;

    fn png(picture: &RgbaImage) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        let written = picture.write_to(&mut bytes, ImageFormat::Png);
        written.expect("a picture can be written");
        bytes.into_inner()
    }

    fn looked_at(jpeg: &[u8]) -> Frame {
        assert_eq!(image::guess_format(jpeg).ok(), Some(ImageFormat::Jpeg));
        first(jpeg, Room::Any).expect("it is a picture").frame
    }

    #[test]
    fn it_is_the_middle_and_not_too_large() {
        // Red at both ends, green in the middle.
        let picture = RgbaImage::from_fn(1800, 600, |x, _| {
            if (600..1200).contains(&x) {
                Rgba([0, 200, 0, 255])
            } else {
                Rgba([200, 0, 0, 255])
            }
        });
        let shown = looked_at(&portrait(&png(&picture)).expect("a picture"));
        assert_eq!((shown.width, shown.height), (512, 512));
        for corner in [0, 511, 511 * 512, 512 * 512 - 1] {
            let pixel = &shown.rgba[corner * 4..][..3];
            assert!(pixel[0] < 60 && pixel[1] > 140, "{pixel:?}");
        }
    }

    #[test]
    fn a_small_one_stays_small_and_nothing_is_white() {
        let picture = RgbaImage::from_pixel(40, 30, Rgba([0, 0, 0, 0]));
        let shown = looked_at(&portrait(&png(&picture)).expect("a picture"));
        assert_eq!((shown.width, shown.height), (30, 30));
        assert!(shown.rgba.iter().all(|&part| part > 250));
    }

    #[test]
    fn what_is_no_picture_is_refused() {
        assert_eq!(portrait(b"hello"), Err(Unreadable));
        let dot = RgbaImage::from_pixel(1, 1, Rgba([0, 0, 0, 255]));
        assert_eq!(portrait(&png(&dot)), Err(Unreadable));
    }
}
