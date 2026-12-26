//! The corners of JavaScript the oracle's behaviour depends on.

/// What `\s` and `String.prototype.trim` count as space.
pub(crate) fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t'..='\r'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `String.prototype.length`.
pub(crate) fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// `Math.round`: halves go up.
pub(crate) fn round(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// `String(number)`, for the sizes of number a setting can hold.
pub(crate) fn number(value: f64) -> String {
    if value.is_infinite() {
        let sign = if value < 0.0 { "-" } else { "" };
        return format!("{sign}Infinity");
    }
    if value == 0.0 {
        return "0".to_owned();
    }
    if value.is_finite() && (value.abs() < 1e-6 || value.abs() >= 1e21) {
        let written = format!("{value:e}");
        return if written.contains("e-") {
            written
        } else {
            written.replace('e', "e+")
        };
    }
    value.to_string()
}
