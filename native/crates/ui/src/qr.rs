//! QR codes. They are dark on light in every theme: that is what a camera needs.

use gtk::cairo;
use gtk::prelude::*;
use qrcodegen::{QrCode, QrCodeEcc, QrSegment};

use crate::parts::name;

/// How much light there is around it, in squares.
const QUIET: i32 = 4;

/// What it says to whoever scans it.
#[derive(Clone, Copy, Debug)]
pub enum Said<'a> {
    Text(&'a str),
    #[cfg_attr(not(test), expect(dead_code, reason = "for safety numbers"))]
    Bytes(&'a [u8]),
}

fn encode(said: Said<'_>) -> Option<QrCode> {
    let segments = match said {
        Said::Text(text) => QrSegment::make_segments(text),
        Said::Bytes(bytes) => vec![QrSegment::make_bytes(bytes)],
    };
    let (least, most) = (qrcodegen::Version::MIN, qrcodegen::Version::MAX);
    QrCode::encode_segments_advanced(&segments, QrCodeEcc::Medium, least, most, None, false).ok()
}

/// One of `side` px, called `label`. `None`: it is too much to be said that way.
pub fn code(said: Said<'_>, side: i32, label: &str) -> Option<gtk::DrawingArea> {
    let code = encode(said)?;
    let area = gtk::DrawingArea::builder()
        .css_classes(["qr"])
        .accessible_role(gtk::AccessibleRole::Img)
        .content_width(side)
        .content_height(side)
        .halign(gtk::Align::Center)
        .overflow(gtk::Overflow::Hidden)
        .build();
    name(&area, label);
    area.set_draw_func(move |area, to, width, height| {
        let ink = area.color();
        let [red, green, blue] = [ink.red(), ink.green(), ink.blue()].map(f64::from);
        to.set_source_rgb(red, green, blue);
        // Or there would be thin lines between the squares.
        to.set_antialias(cairo::Antialias::None);
        let squares = f64::from(code.size() + 2 * QUIET);
        to.scale(f64::from(width) / squares, f64::from(height) / squares);
        for y in 0..code.size() {
            for x in (0..code.size()).filter(|&x| code.get_module(x, y)) {
                to.rectangle(f64::from(x + QUIET), f64::from(y + QUIET), 1.0, 1.0);
            }
        }
        if let Err(error) = to.fill() {
            log::error!("a QR code was not drawn: {error}");
        }
    });
    Some(area)
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Value {
        Text(String),
        Bytes(Vec<u8>),
    }

    #[derive(Deserialize)]
    struct Case {
        input: Value,
        output: Vec<String>,
    }

    #[test]
    fn it_has_the_squares_of_the_web() {
        let cases = include_str!("../tests/golden/qr.json");
        let cases: Vec<Case> = serde_json::from_str(cases).expect("a golden file");
        assert!(cases.len() > 40);
        for Case { input, output } in cases {
            let code = encode(match &input {
                Value::Text(text) => Said::Text(text),
                Value::Bytes(bytes) => Said::Bytes(bytes),
            });
            let code = code.expect("it is short enough");
            let dark = |x, y| if code.get_module(x, y) { '1' } else { '0' };
            let row = |y| (0..code.size()).map(|x| dark(x, y)).collect::<String>();
            let ours: Vec<String> = (0..code.size()).map(row).collect();
            assert_eq!(ours, output);
        }
    }
}
