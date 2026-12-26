//! Values as the recordings write them. The app's scenarios use it too.

use std::fmt::Write as _;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

pub fn digest(text: &str) -> String {
    let mut out = String::new();
    for byte in &Sha256::digest(text)[..8] {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Sines differ in their last digits from one maths library to the next.
fn rounded(url: &str) -> String {
    let is_number = |c: char| c.is_ascii_digit() || c == '.';
    let mut out = String::with_capacity(url.len());
    let mut rest = url;
    while let Some(start) = rest.find(is_number) {
        let (before, from) = rest.split_at(start);
        let end = from.find(|c| !is_number(c)).unwrap_or(from.len());
        let (number, after) = from.split_at(end);
        out.push_str(before);
        match (number.split_once('.'), number.parse::<f64>()) {
            (Some((_, digits)), Ok(value)) if digits.len() > 6 => {
                let _ = write!(out, "{value:.6}");
            }
            _ => out.push_str(number),
        }
        rest = after;
    }
    out + rest
}

/// With `data:` addresses as their digests, as the recording has them.
pub fn plain(value: Value) -> Value {
    match value {
        Value::String(text) if text.starts_with("data:") => {
            Value::String(format!("sha:{}", digest(&rounded(&text))))
        }
        Value::Array(items) => items.into_iter().map(plain).collect(),
        Value::Object(fields) => {
            let fields = fields.into_iter().map(|(key, value)| (key, plain(value)));
            Value::Object(fields.collect::<Map<_, _>>())
        }
        other => other,
    }
}
