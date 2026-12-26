//! Colour maths and zoom steps answer as the TypeScript does.

mod common;

use common::{cases, replay};
use serde::Deserialize;
use snowdrop_theme::color::{self, Rgb};
use snowdrop_theme::zoom::{self, Direction};

#[derive(Debug, Deserialize)]
struct Pair {
    a: String,
    b: String,
    delta: f64,
    alpha: f64,
}

/// JSON has no NaN: the TypeScript's arrives as null.
#[derive(Debug, Deserialize)]
struct Channels {
    r: Option<f64>,
    g: Option<f64>,
    b: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct Parsed {
    rgb: Channels,
    alpha: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct Lch {
    l: f64,
    c: f64,
    h: f64,
}

#[derive(Debug, Deserialize)]
struct Answer {
    hex: Option<Channels>,
    parsed: Option<Parsed>,
    adjusted: String,
    faded: String,
    contrast: f64,
    over: Option<String>,
    oklch: Option<Lch>,
}

fn close(ours: f64, theirs: Option<f64>) -> bool {
    theirs.map_or(ours.is_nan(), |t| (ours - t).abs() < 1e-9)
}

fn same(ours: Rgb, theirs: &Channels) -> bool {
    close(ours.r, theirs.r) && close(ours.g, theirs.g) && close(ours.b, theirs.b)
}

#[test]
fn colours_are_the_same() {
    for case in cases::<Pair, Answer>("color") {
        let Pair { a, b, delta, alpha } = &case.input;
        let (want, at) = (&case.output, format!("{:?}", case.input));
        assert_eq!(color::adjust_lightness(a, *delta), want.adjusted, "{at}");
        assert_eq!(color::with_alpha(a, *alpha), want.faded, "{at}");
        assert_eq!(color::composite_over(a, b), want.over, "{at}");
        assert!(
            close(color::contrast_ratio(a, b), Some(want.contrast)),
            "{at}"
        );
        let hex = color::parse_hex(a);
        assert_eq!(hex.is_some(), want.hex.is_some(), "{at}");
        if let (Some(ours), Some(theirs), Some(lch)) = (hex, &want.hex, &want.oklch) {
            assert!(same(ours, theirs), "{at}");
            let ours = color::rgb_to_oklch(ours);
            assert!(close(ours.l, Some(lch.l)), "{at}");
            assert!(close(ours.c, Some(lch.c)), "{at}");
            // The hue of a grey is noise: any angle at no chroma is the same colour.
            assert!(lch.c < 1e-6 || close(ours.h, Some(lch.h)), "{at}");
        }
        let parsed = color::parse_color(a);
        assert_eq!(parsed.is_some(), want.parsed.is_some(), "{at}");
        if let (Some(ours), Some(theirs)) = (parsed, &want.parsed) {
            assert!(same(ours.rgb, &theirs.rgb), "{at}");
            assert!(close(ours.alpha, theirs.alpha), "{at}");
        }
    }
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Zoomed {
    effective: f64,
    percent: f64,
    nearest: f64,
    up: f64,
    down: f64,
    font_size: f64,
}

#[test]
fn zoom_steps_are_the_same() {
    replay("zoom", |&v: &f64| Zoomed {
        effective: zoom::effective_zoom(v),
        percent: zoom::zoom_percent(v),
        nearest: zoom::nearest_zoom(v),
        up: zoom::step_zoom(v, Direction::In),
        down: zoom::step_zoom(v, Direction::Out),
        font_size: zoom::nearest_font_size(v),
    });
}
