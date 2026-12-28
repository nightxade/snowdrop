//! The icon, and the badge with the number on it.

use std::io::Cursor;

const ICON: &[u8] = include_bytes!("../icon.png");
const RED: [u8; 4] = [0xe5, 0x1c, 0x23, 255];
const WHITE: [u8; 4] = [0xff; 4];

/// Each sign in five rows of three dots, from the left. A font would be a lot for eleven signs.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b001, 0b001, 0b001],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];
const PLUS: [u8; 5] = [0b000, 0b010, 0b111, 0b010, 0b000];
const SIGN_WIDTH: u32 = 3;
const SIGN_HEIGHT: u32 = 5;

/// Red, green, blue and how much it covers, for each pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The icon as it is without a badge.
pub fn icon() -> Picture {
    let mut reader = png::Decoder::new(Cursor::new(ICON))
        .read_info()
        .expect("the icon is a good PNG");
    let mut rgba = vec![0; reader.output_buffer_size().expect("the icon is small")];
    let frame = reader
        .next_frame(&mut rgba)
        .expect("the icon is a good PNG");
    assert_eq!(
        (frame.color_type, frame.bit_depth),
        (png::ColorType::Rgba, png::BitDepth::Eight),
        "the icon has four bytes for each pixel"
    );
    Picture {
        width: frame.width,
        height: frame.height,
        rgba,
    }
}

/// The signs on the badge; more than two would not be legible.
fn signs(count: u32) -> Vec<[u8; 5]> {
    match count {
        0 => Vec::new(),
        1..=9 => vec![DIGITS[count as usize]],
        _ => vec![DIGITS[9], PLUS],
    }
}

impl Picture {
    fn blend(&mut self, (x, y): (u32, u32), colour: [u8; 4], covers: f32) {
        if x >= self.width || y >= self.height {
            return;
        }
        let at = (y * self.width + x) as usize * 4;
        for (old, new) in self.rgba[at..at + 4].iter_mut().zip(colour) {
            let mixed = f32::from(*old) * (1.0 - covers) + f32::from(new) * covers;
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "between two bytes"
            )]
            let mixed = mixed.round() as u8;
            *old = mixed;
        }
    }

    fn dot(&mut self, (left, top): (u32, u32), side: u32) {
        for y in top..top + side {
            for x in left..left + side {
                self.blend((x, y), WHITE, 1.0);
            }
        }
    }

    /// With the number in a red disc at the top right, or as it was for none.
    pub fn with_badge(mut self, count: u32) -> Self {
        let signs = signs(count);
        let Ok(many @ 1..) = u32::try_from(signs.len()) else {
            return self;
        };
        let margin = (self.width / 32).max(1);
        let radius = (self.width * 19 / 64).max(5);
        let middle = (self.width.saturating_sub(radius + margin), radius + margin);
        self.disc(middle, radius);

        let dot = (radius / 5).max(1);
        // A dot between two signs.
        let width = (many * (SIGN_WIDTH + 1) - 1) * dot;
        let mut left = middle.0.saturating_sub(width / 2);
        let top = middle.1.saturating_sub(SIGN_HEIGHT * dot / 2);
        for sign in signs {
            for (row, dots) in (0..).zip(sign) {
                for column in (0..SIGN_WIDTH).filter(|c| dots >> (SIGN_WIDTH - 1 - c) & 1 == 1) {
                    self.dot((left + column * dot, top + row * dot), dot);
                }
            }
            left += (SIGN_WIDTH + 1) * dot;
        }
        self
    }

    fn disc(&mut self, (x, y): (u32, u32), radius: u32) {
        #[allow(clippy::cast_precision_loss, reason = "an icon is small")]
        let away = |from: u32, to: u32| from as f32 - to as f32 + 0.5;
        #[allow(clippy::cast_precision_loss, reason = "an icon is small")]
        let edge = radius as f32 + 0.5;
        for row in y.saturating_sub(radius + 1)..=y + radius + 1 {
            for column in x.saturating_sub(radius + 1)..=x + radius + 1 {
                // It is smooth where the edge goes through a pixel.
                let covers = (edge - away(column, x).hypot(away(row, y))).clamp(0.0, 1.0);
                self.blend((column, row), RED, covers);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(side: u32) -> Picture {
        Picture {
            width: side,
            height: side,
            rgba: vec![0; side as usize * side as usize * 4],
        }
    }

    fn pixel(picture: &Picture, x: u32, y: u32) -> &[u8] {
        &picture.rgba[(y * picture.width + x) as usize * 4..][..4]
    }

    #[test]
    fn with_nothing_unread_it_is_the_icon() {
        assert_eq!(icon().with_badge(0), icon());
        assert_eq!((icon().width, icon().height), (128, 128));
    }

    #[test]
    fn the_badge_is_red_at_the_top_right_and_leaves_the_rest() {
        let badged = plain(32).with_badge(3);
        // The disc is centred on (22, 10), nine wide each way.
        assert_eq!(pixel(&badged, 22, 2), [0xe5, 0x1c, 0x23, 0xff]);
        assert_eq!(pixel(&badged, 2, 2), [0; 4]);
        assert_eq!(pixel(&badged, 22, 30), [0; 4]);
    }

    /// The number as rows of dots, read back from the badge.
    fn read(count: u32, columns: u32) -> Vec<String> {
        // Its disc is centred on (87, 41) with a radius of 38: a dot is 7 wide.
        let badged = plain(128).with_badge(count);
        let left = 87 - columns * 7 / 2;
        (0..5)
            .map(|row| {
                let at = |column| pixel(&badged, left + column * 7 + 3, 41 - 17 + row * 7 + 3);
                let dots = (0..columns).map(|column| at(column) == [0xff; 4]);
                dots.map(|white| if white { '#' } else { '.' }).collect()
            })
            .collect()
    }

    #[test]
    fn up_to_nine_it_says_how_many_and_from_there_only_that_it_is_more() {
        assert_eq!(read(4, 3), ["#.#", "#.#", "###", "..#", "..#"]);
        let more = ["###....", "#.#..#.", "###.###", "..#..#.", "###...."];
        assert_eq!(read(10, 7), more);
        assert_eq!(read(12_345, 7), more);
    }

    #[test]
    fn a_tiny_icon_is_no_trouble() {
        for side in 1..16 {
            plain(side).with_badge(99);
        }
    }
}
