//! A small copy of a picture, kept with the message it was sent in.

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};

use crate::{Room, Unreadable, first};

const QUALITY: u8 = 80;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
    /// The width and height of the picture itself.
    pub size: (u32, u32),
}

/// The picture, or its first frame, at most `side` pixels wide and high.
pub fn preview(bytes: &[u8], side: u32) -> Result<Preview, Unreadable> {
    let picture = first(bytes, Room::Within(side, side))?;
    let (width, height, rgba) = (
        picture.frame.width,
        picture.frame.height,
        picture.frame.rgba,
    );
    let mut bytes = Vec::new();
    let is_solid = rgba.chunks_exact(4).all(|pixel| pixel[3] == u8::MAX);
    let (content_type, written) = if is_solid {
        let rgb: Vec<u8> = rgba
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        let encoder = JpegEncoder::new_with_quality(&mut bytes, QUALITY);
        let written = encoder.write_image(&rgb, width, height, ExtendedColorType::Rgb8);
        ("image/jpeg", written)
    } else {
        // What is behind it shows through.
        let encoder = PngEncoder::new(&mut bytes);
        let written = encoder.write_image(&rgba, width, height, ExtendedColorType::Rgba8);
        ("image/png", written)
    };
    written.map_err(|_| Unreadable)?;
    Ok(Preview {
        bytes,
        content_type,
        size: picture.size,
    })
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

    #[test]
    fn a_large_one_is_made_smaller_and_says_how_large_it_was() {
        let picture = png(&RgbaImage::from_pixel(1200, 600, Rgba([0, 90, 0, 255])));
        let small = preview(&picture, 512).expect("a picture");
        assert_eq!(
            (small.content_type, small.size),
            ("image/jpeg", (1200, 600))
        );
        let shown = first(&small.bytes, Room::Any).expect("a picture").frame;
        assert_eq!((shown.width, shown.height), (512, 256));
    }

    #[test]
    fn what_is_see_through_stays_so_and_a_small_one_keeps_its_size() {
        let picture = png(&RgbaImage::from_pixel(40, 30, Rgba([9, 9, 9, 100])));
        let small = preview(&picture, 512).expect("a picture");
        assert_eq!(small.content_type, "image/png");
        let shown = first(&small.bytes, Room::Any).expect("a picture").frame;
        assert_eq!((shown.width, shown.height), (40, 30));
        assert_eq!(shown.rgba[3], 100);
    }

    #[test]
    fn what_is_no_picture_has_none() {
        assert_eq!(preview(b"hello", 512), Err(Unreadable));
    }
}
