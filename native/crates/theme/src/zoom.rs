//! Zoom and text size, as the Appearance page, the zoom keys and the engine share them.
//!
//! The stored zoom is the number the user sees (1 is "100%"); the page is scaled by that times
//! [`ZOOM_BASE`] (DECISIONS H18b).

use crate::js;

/// The scale under the user's zoom: 100% draws as the old 90%.
pub const ZOOM_BASE: f64 = 0.9;

/// The zoom steps of Appearance, Ctrl+=, Ctrl+- and Ctrl+wheel.
pub const ZOOM_STEPS: [f64; 10] = [0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

pub const ZOOM_MIN: f64 = ZOOM_STEPS[0];
pub const ZOOM_MAX: f64 = ZOOM_STEPS[ZOOM_STEPS.len() - 1];

/// The message text sizes in px; 15 is the default.
pub const FONT_SIZES: [f64; 9] = [12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0, 20.0, 24.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    In,
    Out,
}

/// The nearest step of an ascending list, the lower one on a tie.
fn nearest(steps: &[f64], value: f64) -> usize {
    let mut best = 0;
    for (at, step) in steps.iter().enumerate() {
        if (step - value).abs() < (steps[best] - value).abs() - 1e-9 {
            best = at;
        }
    }
    best
}

/// What the page is scaled by, rounded so that 1.1 gives 0.99 and not 0.9900000000000001.
pub fn effective_zoom(zoom: f64) -> f64 {
    js::round(zoom * ZOOM_BASE * 10000.0) / 10000.0
}

/// 1.25 is 125.
pub fn zoom_percent(zoom: f64) -> f64 {
    js::round(zoom * 100.0)
}

/// The step a stored zoom shows as; the stored value keeps working.
pub fn nearest_zoom(zoom: f64) -> f64 {
    ZOOM_STEPS[nearest(&ZOOM_STEPS, zoom)]
}

/// One step from the step nearest `current`; the ends stay put.
pub fn step_zoom(current: f64, direction: Direction) -> f64 {
    let at = nearest(&ZOOM_STEPS, current);
    let next = match direction {
        Direction::In => (at + 1).min(ZOOM_STEPS.len() - 1),
        Direction::Out => at.saturating_sub(1),
    };
    ZOOM_STEPS[next]
}

/// The size a stored text size shows as.
pub fn nearest_font_size(size: f64) -> f64 {
    FONT_SIZES[nearest(&FONT_SIZES, size)]
}
