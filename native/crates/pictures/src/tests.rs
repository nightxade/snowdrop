use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Rgba};

use super::*;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// Red on its left half, blue on the right.
fn halves(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, _| {
        Rgba(if x < width / 2 { RED } else { BLUE })
    })
}

fn written(picture: &RgbaImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let picture = DynamicImage::from(picture.clone());
    let picture = if format == ImageFormat::Jpeg {
        picture.to_rgb8().into()
    } else {
        picture
    };
    picture.write_to(&mut out, format).expect("it is written");
    out.into_inner()
}

fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
    let at = usize::try_from((y * frame.width + x) * 4).expect("a small one");
    frame.rgba[at..at + 4].try_into().expect("four bytes")
}

fn is_near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 12)
}

fn gif(repeat: Repeat, colors: &[[u8; 4]], delay: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = GifEncoder::new(&mut out);
    encoder.set_repeat(repeat).expect("it is new");
    for color in colors {
        let picture = RgbaImage::from_pixel(8, 4, Rgba(*color));
        let delay = Delay::from_numer_denom_ms(delay, 1);
        let frame = image::Frame::from_parts(picture, 0, 0, delay);
        encoder.encode_frame(frame).expect("it is written");
    }
    drop(encoder);
    out
}

#[test]
fn every_kind_is_read_whatever_it_is_called() {
    use ImageFormat::{Bmp, Gif, Jpeg, Png, WebP};
    let picture = halves(64, 32);
    for format in [Bmp, Gif, Jpeg, Png, WebP] {
        let first = first(&written(&picture, format), Room::Any).expect("a picture");
        assert!(!first.moves);
        assert_eq!((first.frame.width, first.frame.height), (64, 32));
        assert!(is_near(pixel(&first.frame, 5, 5), RED), "{format:?}");
        assert!(is_near(pixel(&first.frame, 60, 5), BLUE), "{format:?}");
    }
}

#[test]
fn it_is_no_larger_than_its_place_needs() {
    let bytes = written(&halves(400, 200), ImageFormat::Png);
    let size = |room| {
        let First { frame, size, .. } = first(&bytes, room).expect("a picture");
        // What it was is known still.
        assert_eq!(size, (400, 200));
        (frame.width, frame.height)
    };
    assert_eq!(size(Room::Within(100, 100)), (100, 50));
    assert_eq!(size(Room::Over(100, 100)), (200, 100));
    assert_eq!(size(Room::Within(1000, 1000)), (400, 200));
    assert_eq!(size(Room::Over(1000, 10)), (400, 200));
    assert_eq!(size(Room::Within(1, 1)), (1, 1));
}

#[test]
fn a_photo_stands_the_way_its_camera_was_held() {
    let mut bytes = written(&halves(64, 32), ImageFormat::Jpeg);
    // Exif with nothing but the orientation 6: a quarter turn to the right.
    let exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    let length = u16::try_from(exif.len() + 2).expect("a short one");
    let mut part = vec![0xff, 0xe1];
    part.extend(length.to_be_bytes());
    part.extend(exif);
    bytes.splice(2..2, part);
    let frame = first(&bytes, Room::Any).expect("a picture").frame;
    assert_eq!((frame.width, frame.height), (32, 64));
    assert!(is_near(pixel(&frame, 5, 5), RED));
    assert!(is_near(pixel(&frame, 5, 60), BLUE));
}

#[test]
fn colours_of_a_phone_become_plain_ones() {
    let profile = moxcms::ColorProfile::new_display_p3();
    let profile = profile.encode().expect("it is written");
    let mut pixels = [200, 50, 50, 128];
    color::to_srgb(&mut pixels, &profile);
    // The same colour takes more red where there is less to be had.
    assert!(pixels[0] > 210, "{pixels:?}");
    assert_eq!(pixels[3], 128);
    let mut same = [200, 50, 50, 128];
    color::to_srgb(&mut same, b"no profile");
    assert_eq!(same, [200, 50, 50, 128]);
}

#[test]
fn what_is_no_picture_is_refused() {
    let png = written(&halves(64, 64), ImageFormat::Png);
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#;
    let mut huge = png.clone();
    // The width in its header.
    huge[16..20].copy_from_slice(&0x7fff_ffff_u32.to_be_bytes());
    for bytes in [&b""[..], b"hello", svg, &png[..60], &huge] {
        assert_eq!(first(bytes, Room::Any), Err(Unreadable));
    }
}

#[test]
fn a_moving_picture_is_played_as_often_as_it_says() {
    let bytes = gif(Repeat::Finite(2), &[RED, BLUE], 50);
    assert!(first(&bytes, Room::Any).expect("a picture").moves);
    let mut seen = Vec::new();
    play(&bytes, Room::Any, |frame, stays| {
        seen.push((pixel(&frame, 0, 0), stays.as_millis()));
        seen.len() < 100
    });
    assert_eq!(seen, [(RED, 50), (BLUE, 50), (RED, 50), (BLUE, 50)]);
}

#[test]
fn one_without_an_end_goes_on_until_nobody_looks() {
    let bytes = gif(Repeat::Infinite, &[RED, BLUE], 0);
    let mut shown = 0;
    play(&bytes, Room::Any, |_, stays| {
        // It asks for no time at all.
        assert_eq!(stays, USUAL);
        shown += 1;
        shown < 7
    });
    assert_eq!(shown, 7);
}

#[test]
fn a_gif_with_one_frame_does_not_move() {
    let bytes = gif(Repeat::Infinite, &[RED], 50);
    assert!(!first(&bytes, Room::Any).expect("a picture").moves);
    play(&bytes, Room::Any, |_, _| panic!("there is nothing to play"));
}
