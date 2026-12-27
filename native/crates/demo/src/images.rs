//! Pictures drawn from the random source, so the demo needs no files.

use std::f64::consts::PI;
use std::fmt::Write as _;

use snowdrop_core::backend::Media;
use snowdrop_core::data_url::encode_component;
use snowdrop_domain::message::Attachment;

use crate::content::ImageKind;
use crate::random::Random;

const SVG: &str = "image/svg+xml";

const PALETTES: [[&str; 4]; 4] = [
    ["#1d2b53", "#7e2553", "#d4744a", "#ffcc70"],
    ["#0f2027", "#2c5364", "#78c2ad", "#f2e8cf"],
    ["#2d1e2f", "#6d3b47", "#e07a5f", "#f4d58d"],
    ["#14213d", "#3a506b", "#5bc0be", "#fca311"],
];

/// `shapes` on a canvas of that size.
fn svg(w: u32, h: u32, shapes: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}">{shapes}</svg>"#
    )
}

/// The jagged upper edge of a mountain range, as points of a polygon.
fn ridge(rnd: &mut Random, width: f64, base: f64, amplitude: f64, steps: u32) -> String {
    let mut points = format!("0,{base}");
    for i in 1..=steps {
        let x = (f64::from(i) / f64::from(steps) * width).round();
        let y = (base - rnd.unit() * amplitude).round();
        let _ = write!(points, " {x},{y}");
    }
    points
}

fn peaks(rnd: &mut Random) -> (u32, u32, String) {
    let (w, h) = (1200, 800);
    let [sky, far, near, sun] = *rnd.pick(&PALETTES);
    let mut layers = String::new();
    for (i, color) in [(0u32, far), (1, near), (2, sky)] {
        let deep = f64::from(i);
        let points = ridge(
            rnd,
            f64::from(w),
            520.0 + deep * 90.0,
            220.0 - deep * 50.0,
            7 + i * 3,
        );
        let opacity = 0.75 + deep * 0.1;
        let _ = write!(
            layers,
            r#"<polygon points="{points} {w},{h} 0,{h}" fill="{color}" opacity="{opacity}"/>"#
        );
    }
    let sun_x = rnd.int(200, 1000);
    let shapes = format!(
        r#"<defs><linearGradient id="s" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{sky}"/><stop offset="1" stop-color="{sun}"/></linearGradient></defs><rect width="{w}" height="{h}" fill="url(#s)"/><circle cx="{sun_x}" cy="260" r="70" fill="{sun}" opacity=".9"/>{layers}"#
    );
    (w, h, shapes)
}

fn sunset(rnd: &mut Random) -> (u32, u32, String) {
    let (w, h) = (1080, 1080);
    let [deep, mid, warm, light] = *rnd.pick(&PALETTES);
    let mut waves = String::new();
    for i in 0..9 {
        let y = 640 + i * 42;
        let inset = 80 + i * rnd.int(10, 40);
        let width = i64::from(w) - inset * 2;
        let height = 6 + i;
        let opacity = 0.5 - f64::from(i32::try_from(i).unwrap_or_default()) * 0.04;
        let _ = write!(
            waves,
            r#"<rect x="{inset}" y="{y}" width="{width}" height="{height}" rx="4" fill="{light}" opacity="{opacity}"/>"#
        );
    }
    let (middle, sea) = (w / 2, h - 620);
    let radius = rnd.int(150, 220);
    let shapes = format!(
        r#"<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{deep}"/><stop offset=".55" stop-color="{mid}"/><stop offset="1" stop-color="{warm}"/></linearGradient></defs><rect width="{w}" height="{h}" fill="url(#g)"/><circle cx="{middle}" cy="600" r="{radius}" fill="{light}"/><rect y="620" width="{w}" height="{sea}" fill="{deep}" opacity=".85"/>{waves}"#
    );
    (w, h, shapes)
}

fn bars(rnd: &mut Random) -> (u32, u32, String) {
    const COUNT: u32 = 8;
    const WIDTH: u32 = 90;
    let (w, h) = (1200, 700);
    let [back, _, accent, front] = *rnd.pick(&PALETTES);
    let gap = f64::from(w - 160 - COUNT * WIDTH) / f64::from(COUNT - 1);
    let mut columns = String::new();
    for i in 0..COUNT {
        let height = rnd.int(120, 460);
        let x = (80.0 + f64::from(i) * (f64::from(WIDTH) + gap)).round();
        let y = 600 - height;
        let (color, opacity) = if i == COUNT - 1 {
            (accent, 1.0)
        } else {
            (front, 0.55)
        };
        let _ = write!(
            columns,
            r#"<rect x="{x}" y="{y}" width="{WIDTH}" height="{height}" rx="10" fill="{color}" opacity="{opacity}"/>"#
        );
    }
    let line = w - 120;
    let shapes = format!(
        r#"<rect width="{w}" height="{h}" fill="{back}"/><rect x="60" y="602" width="{line}" height="3" fill="{front}" opacity=".4"/>{columns}"#
    );
    (w, h, shapes)
}

fn palette(rnd: &mut Random) -> (u32, u32, String) {
    let (w, h) = (1200, 800);
    let colors = *rnd.pick(&PALETTES);
    let mut cards = String::new();
    for (x, color) in (80..).step_by(270).zip(colors) {
        let caption = x + 24;
        let length = rnd.int(90, 180);
        let _ = write!(
            cards,
            r##"<rect x="{x}" y="160" width="230" height="420" rx="24" fill="{color}"/><rect x="{caption}" y="610" width="{length}" height="18" rx="9" fill="#e9e7e4" opacity=".7"/>"##
        );
    }
    let shapes = format!(
        r##"<rect width="{w}" height="{h}" fill="#1b1d22"/><rect x="80" y="80" width="360" height="30" rx="15" fill="#e9e7e4" opacity=".85"/>{cards}"##
    );
    (w, h, shapes)
}

fn garden(rnd: &mut Random) -> (u32, u32, String) {
    const LEAVES: [&str; 4] = ["#2f6f3e", "#4f9a53", "#7cc36b", "#a8d672"];
    const BLOOMS: [&str; 5] = ["#d4744a", "#f5b44a", "#f0506e", "#ffd6e0", "#c38bff"];
    let (w, h) = (1000, 1000);
    let mut plants = String::new();
    for _ in 0..26 {
        let (x, y) = (rnd.int(0, w), rnd.int(300, h));
        let long = rnd.int(40, 110);
        let short = (f64::from(i32::try_from(long).unwrap_or_default()) * 0.55).round();
        let turn = rnd.int(-60, 60);
        let color = rnd.pick(&LEAVES);
        let _ = write!(
            plants,
            r#"<ellipse cx="{x}" cy="{y}" rx="{long}" ry="{short}" transform="rotate({turn} {x} {y})" fill="{color}"/>"#
        );
    }
    for _ in 0..14 {
        let (x, y) = (rnd.int(60, w - 60), rnd.int(260, h - 60));
        let color = rnd.pick(&BLOOMS);
        let radius = rnd.int(18, 34);
        let _ = write!(
            plants,
            r##"<circle cx="{x}" cy="{y}" r="{radius}" fill="{color}"/><circle cx="{x}" cy="{y}" r="8" fill="#fff4c2"/>"##
        );
    }
    let soil = h - 320;
    let shapes = format!(
        r##"<rect width="{w}" height="{h}" fill="#cfe8f3"/><rect y="320" width="{w}" height="{soil}" fill="#6b4f3a"/>{plants}"##
    );
    (1000, 1000, shapes)
}

fn url_of(svg: &str) -> String {
    format!("data:{SVG};charset=utf-8,{}", encode_component(svg))
}

/// The picture of a person or a group, always the same for the same one.
pub fn face(of: &str) -> Media {
    const SIDE: u32 = 96;
    let hash = of
        .bytes()
        .fold(7, |hash: u32, byte| (hash * 31 + u32::from(byte)) % 9973);
    let [dark, _, warm, light] = PALETTES[hash as usize % PALETTES.len()];
    let sun = 26 + hash / 4 % 44;
    let shapes = format!(
        r#"<rect width="{SIDE}" height="{SIDE}" fill="{light}"/><circle cx="{sun}" cy="36" r="15" fill="{warm}"/><path d="M0 74 Q {sun} 44 {SIDE} 66 V {SIDE} H 0 Z" fill="{dark}"/>"#
    );
    Media {
        content_type: SVG.to_owned(),
        bytes: svg(SIDE, SIDE, &shapes).into_bytes().into(),
    }
}

pub fn picture(rnd: &mut Random, kind: ImageKind, id: String) -> Attachment {
    let (name, (width, height, shapes)) = match kind {
        ImageKind::Peaks => ("peaks", peaks(rnd)),
        ImageKind::Sunset => ("sunset", sunset(rnd)),
        ImageKind::Bars => ("bars", bars(rnd)),
        ImageKind::Palette => ("palette", palette(rnd)),
        ImageKind::Garden => ("garden", garden(rnd)),
    };
    let svg = svg(width, height, &shapes);
    Attachment {
        content_type: SVG.to_owned(),
        file_name: Some(format!("{name}-{}.svg", id.get(..6).unwrap_or(&id))),
        size: Some(svg.len() as u64),
        width: Some(width),
        height: Some(height),
        url: Some(url_of(&svg)),
        id,
        ..Attachment::default()
    }
}

/// The picture of the sticker for `emoji`: the emoji on a blob with a white edge, and nothing
/// behind it. It depends on nothing else, and draws nothing from the random source.
pub fn sticker_url(emoji: &str) -> String {
    const SIZE: u32 = 300;
    let hash = emoji
        .chars()
        .fold(0, |hash, c| (hash * 31 + u32::from(c)) % 997);
    let [_, _, blob, _] = PALETTES[hash as usize % PALETTES.len()];
    let middle = f64::from(SIZE / 2);
    let edge: Vec<String> = (0..10u32)
        .map(|i| {
            let angle = f64::from(i) / 10.0 * PI * 2.0;
            let radius = 110.0 + f64::from((hash + i * 37) % 29) - 14.0;
            let (x, y) = (angle.cos() * radius, angle.sin() * radius);
            format!("{},{}", middle + x, middle + y)
        })
        .collect();
    let edge = edge.join(" ");
    url_of(&svg(
        SIZE,
        SIZE,
        &format!(
            r##"<polygon points="{edge}" fill="{blob}" stroke="#ffffff" stroke-width="10" stroke-linejoin="round"/><text x="{middle}" y="{middle}" font-size="130" text-anchor="middle" dominant-baseline="central">{emoji}</text>"##
        ),
    ))
}
