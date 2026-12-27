//! Colour maths for accent derivation.
//!
//! Hover and active shades are computed in OKLCH so that lightening an accent keeps its perceived
//! hue and saturation. Colours out of gamut are brought back by reducing chroma, not by clipping
//! channels, which would shift the hue.

use crate::js;

/// Channels from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub rgb: Rgb,
    pub alpha: f64,
}

fn unit(byte: u32) -> f64 {
    f64::from(byte & 255) / 255.0
}

/// `#rgb` or `#rrggbb`, with or without the `#`.
pub fn parse_hex(text: &str) -> Option<Rgb> {
    let text = js::trim(text);
    let digits = text.strip_prefix('#').unwrap_or(text);
    if !matches!(digits.len(), 3 | 6) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let long: String = if digits.len() == 3 {
        digits.chars().flat_map(|c| [c, c]).collect()
    } else {
        digits.to_owned()
    };
    let n = u32::from_str_radix(&long, 16).ok()?;
    Some(Rgb {
        r: unit(n >> 16),
        g: unit(n >> 8),
        b: unit(n),
    })
}

/// 0 to 255, or nothing for a channel that is not a number.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to a byte first"
)]
fn byte(channel: f64) -> Option<u8> {
    (!channel.is_nan()).then(|| js::round(channel.clamp(0.0, 1.0) * 255.0) as u8)
}

pub fn to_hex(Rgb { r, g, b }: Rgb) -> String {
    // A channel such as `1.2.3` is not a number; the TypeScript writes it as NaN.
    let pair = |v| byte(v).map_or_else(|| "NaN".to_owned(), |v| format!("{v:02x}"));
    format!("#{}{}{}", pair(r), pair(g), pair(b))
}

fn to_linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(v: f64) -> f64 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

#[allow(
    clippy::many_single_char_names,
    reason = "the names of the colour spaces"
)]
pub fn rgb_to_oklch(rgb: Rgb) -> Oklch {
    let (r, g, b) = (to_linear(rgb.r), to_linear(rgb.g), to_linear(rgb.b));
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    let lightness = 0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s;
    let a = 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s;
    let b = 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s;
    let mut h = (b.atan2(a) * 180.0) / std::f64::consts::PI;
    if h < 0.0 {
        h += 360.0;
    }
    Oklch {
        l: lightness,
        c: a.hypot(b),
        h,
    }
}

/// Channels may fall outside 0 to 1.
#[allow(
    clippy::many_single_char_names,
    reason = "the names of the colour spaces"
)]
fn oklch_to_rgb_unclamped(Oklch { l, c, h }: Oklch) -> Rgb {
    let hue = (h * std::f64::consts::PI) / 180.0;
    let a = c * hue.cos();
    let b = c * hue.sin();
    let cube = |v: f64| v.powf(3.0);
    let lc = cube(l + 0.396_337_777_4 * a + 0.215_803_757_3 * b);
    let m = cube(l - 0.105_561_345_8 * a - 0.063_854_172_8 * b);
    let s = cube(l - 0.089_484_177_5 * a - 1.291_485_548 * b);
    Rgb {
        r: from_linear(4.076_741_662_1 * lc - 3.307_711_591_3 * m + 0.230_969_929_2 * s),
        g: from_linear(-1.268_438_004_6 * lc + 2.609_757_401_1 * m - 0.341_319_396_5 * s),
        b: from_linear(-0.004_196_086_3 * lc - 0.703_418_614_7 * m + 1.707_614_701 * s),
    }
}

fn in_gamut(Rgb { r, g, b }: Rgb) -> bool {
    const EPSILON: f64 = 1e-4;
    [r, g, b]
        .iter()
        .all(|v| (-EPSILON..=1.0 + EPSILON).contains(v))
}

pub fn oklch_to_rgb(color: Oklch) -> Rgb {
    let l = color.l.clamp(0.0, 1.0);
    let at = |c| oklch_to_rgb_unclamped(Oklch { l, c, h: color.h });
    let rgb = at(color.c);
    if in_gamut(rgb) {
        return rgb;
    }
    let (mut low, mut high) = (0.0, color.c);
    for _ in 0..24 {
        let mid = f64::midpoint(low, high);
        if in_gamut(at(mid)) {
            low = mid;
        } else {
            high = mid;
        }
    }
    at(low)
}

/// Shifts perceived lightness by `delta` (-1 to 1), keeping the hue. Not a hex colour: unchanged.
pub fn adjust_lightness(hex: &str, delta: f64) -> String {
    parse_hex(hex).map_or_else(
        || hex.to_owned(),
        |rgb| {
            let lch = rgb_to_oklch(rgb);
            to_hex(oklch_to_rgb(Oklch {
                l: lch.l + delta,
                ..lch
            }))
        },
    )
}

/// `rgba()` of a hex colour. Not a hex colour: unchanged.
pub fn with_alpha(hex: &str, alpha: f64) -> String {
    let Some(Rgb { r, g, b }) = parse_hex(hex) else {
        return hex.to_owned();
    };
    let c = |v| js::number(js::round(v * 255.0));
    format!("rgba({}, {}, {}, {})", c(r), c(g), c(b), js::number(alpha))
}

/// `share` of `a` and the rest of `b`, mixed as `color-mix(in oklab, …)` does.
pub fn mix(a: &str, b: &str, share: f64) -> Option<String> {
    let [a, b] = [a, b].map(|hex| parse_hex(hex).map(rgb_to_oklch));
    let lab = |lch: Oklch| {
        let hue = lch.h.to_radians();
        [lch.l, lch.c * hue.cos(), lch.c * hue.sin()]
    };
    let (one, other) = (lab(a?), lab(b?));
    let [l, a, b]: [f64; 3] =
        std::array::from_fn(|at| share.mul_add(one[at], (1.0 - share) * other[at]));
    Some(to_hex(oklch_to_rgb(Oklch {
        l,
        c: a.hypot(b),
        h: b.atan2(a).to_degrees(),
    })))
}

pub fn relative_luminance(Rgb { r, g, b }: Rgb) -> f64 {
    0.2126 * to_linear(r) + 0.7152 * to_linear(g) + 0.0722 * to_linear(b)
}

/// WCAG contrast of two hex colours; 1 when either is not one.
pub fn contrast_ratio(a: &str, b: &str) -> f64 {
    let (Some(a), Some(b)) = (parse_hex(a), parse_hex(b)) else {
        return 1.0;
    };
    let (a, b) = (relative_luminance(a), relative_luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The inside of `rgb(…)` or `rgba(…)`.
fn arguments(css: &str) -> Option<&str> {
    let css = js::trim(css);
    let name = css.get(..3)?;
    if !name.eq_ignore_ascii_case("rgb") {
        return None;
    }
    let rest = &css[3..];
    let rest = rest.strip_prefix(['a', 'A']).unwrap_or(rest);
    rest.strip_prefix('(')?.strip_suffix(')')
}

fn digits_and_dots(text: &str) -> (&str, &str) {
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    text.split_at(end)
}

/// Three numbers and an optional alpha, spaced or comma-separated.
fn numbers(arguments: &str) -> Option<([&str; 3], Option<&str>)> {
    let between = |c: char| js::is_space(c) || c == ',';
    let mut rest = arguments.trim_start_matches(js::is_space);
    let mut channels = [""; 3];
    for (at, channel) in channels.iter_mut().enumerate() {
        if at > 0 {
            let next = rest.trim_start_matches(between);
            if next.len() == rest.len() {
                return None;
            }
            rest = next;
        }
        (*channel, rest) = digits_and_dots(rest);
        if channel.is_empty() {
            return None;
        }
    }
    rest = rest.trim_start_matches(js::is_space);
    if rest.is_empty() {
        return Some((channels, None));
    }
    rest = rest.strip_prefix([',', '/'])?;
    let written = rest.trim_start_matches(js::is_space);
    let (number, after) = digits_and_dots(written);
    let percent = after.strip_prefix('%');
    let alpha = &written[..number.len() + usize::from(percent.is_some())];
    let after = percent.unwrap_or(after);
    (!number.is_empty() && js::trim(after).is_empty()).then_some((channels, Some(alpha)))
}

/// `#rgb`, `#rrggbb`, `rgb()` and `rgba()`.
pub fn parse_color(css: &str) -> Option<Color> {
    if let Some(rgb) = parse_hex(css) {
        return Some(Color { rgb, alpha: 1.0 });
    }
    let (channels, alpha) = numbers(arguments(css)?)?;
    let number = |v: &str| v.parse::<f64>().unwrap_or(f64::NAN);
    let [r, g, b] = channels.map(|v| {
        let n = number(v);
        // `f64::min` would swallow the NaN that the TypeScript keeps.
        if n > 255.0 { 1.0 } else { n / 255.0 }
    });
    let alpha = alpha.map_or(1.0, |a| {
        a.strip_suffix('%')
            .map_or_else(|| number(a), |p| number(p) / 100.0)
    });
    Some(Color {
        rgb: Rgb { r, g, b },
        alpha: alpha.clamp(0.0, 1.0),
    })
}

/// The opaque colour seen when `top` (which may be translucent, like the hover tint) is painted over
/// the opaque hex `base`.
pub fn composite_over(top: &str, base: &str) -> Option<String> {
    let top = parse_color(top)?;
    let base = parse_hex(base)?;
    let mix = |f: f64, g: f64| f * top.alpha + g * (1.0 - top.alpha);
    Some(to_hex(Rgb {
        r: mix(top.rgb.r, base.r),
        g: mix(top.rgb.g, base.g),
        b: mix(top.rgb.b, base.b),
    }))
}

#[cfg(test)]
mod tests {
    use super::mix;

    #[test]
    fn a_mix_is_between_the_two() {
        let of = |share| mix("#ffffff", "#000000", share);
        assert_eq!(of(0.0).as_deref(), Some("#000000"));
        assert_eq!(of(1.0).as_deref(), Some("#ffffff"));
        // Half as light to the eye, not half the number.
        assert_eq!(of(0.5).as_deref(), Some("#636363"));
        assert_eq!(mix("white", "#000000", 0.5), None);
    }
}
