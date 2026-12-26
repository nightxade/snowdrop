//! Reading JSON that may be wrong anywhere. signal-cli writes absent values as `null` and grows new
//! fields every release, so a field that does not read is absent rather than an error, and an item
//! of a list that does not read is left out.

use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// Something a value may or may not be.
pub(crate) trait Wire: Sized {
    fn read(value: Value) -> Option<Self>;
}

macro_rules! plain_wire {
    ($($type:ty),*) => {$(
        impl Wire for $type {
            fn read(value: Value) -> Option<Self> {
                serde_json::from_value(value).ok()
            }
        }
    )*};
}
plain_wire!(String, bool, f64);

/// A field that stands at its default when it is absent or does not read.
pub(crate) fn or_default<'de, D: Deserializer<'de>, T: Wire + Default>(
    d: D,
) -> Result<T, D::Error> {
    maybe(d).map(Option::unwrap_or_default)
}

/// For structs: serde would also take an array, field by field.
pub(crate) fn object<T: DeserializeOwned>(value: Value) -> Option<T> {
    value.is_object().then(|| T::deserialize(value).ok())?
}

macro_rules! record {
    ($($type:ty),* $(,)?) => {$(
        impl $crate::lenient::Wire for $type {
            fn read(value: serde_json::Value) -> Option<Self> {
                $crate::lenient::object(value)
            }
        }
    )*};
}
pub(crate) use record;

/// Wire types name people and carry what they wrote: `Debug` writes only the type.
macro_rules! private_debug {
    ($($type:ident),* $(,)?) => {$(
        impl std::fmt::Debug for $type {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(stringify!($type))
            }
        }
    )*};
}
pub(crate) use private_debug;

/// A field that is absent when it does not read.
pub(crate) fn maybe<'de, D: Deserializer<'de>, T: Wire>(d: D) -> Result<Option<T>, D::Error> {
    let value = Value::deserialize(d)?;
    Ok(if value.is_null() {
        None
    } else {
        T::read(value)
    })
}

pub(crate) fn items<T: Wire>(value: Value) -> Vec<T> {
    match value {
        Value::Array(items) => items.into_iter().filter_map(T::read).collect(),
        _ => Vec::new(),
    }
}

/// A list without the items that do not read; anything else is an empty one.
pub(crate) fn list<'de, D: Deserializer<'de>, T: Wire>(d: D) -> Result<Vec<T>, D::Error> {
    Value::deserialize(d).map(items)
}

/// A field that may be absent, but that takes its parent with it when it is wrong.
pub(crate) fn strict<'de, D: Deserializer<'de>, T: Wire>(d: D) -> Result<Option<T>, D::Error> {
    match Value::deserialize(d)? {
        Value::Null => Ok(None),
        value => T::read(value)
            .map(Some)
            .ok_or_else(|| D::Error::custom("a part that does not read")),
    }
}

/// A part its parent cannot do without.
pub(crate) fn required<'de, D: Deserializer<'de>, T: Wire>(d: D) -> Result<T, D::Error> {
    T::read(Value::deserialize(d)?).ok_or_else(|| D::Error::custom("a part that does not read"))
}

/// Parses what the daemon sent. Java strings may hold half a surrogate pair, which JSON can spell
/// and Rust cannot: it becomes U+FFFD, rather than losing everything sent with it.
pub fn parse_json(json: &str) -> Option<Value> {
    serde_json::from_str(json)
        .ok()
        .or_else(|| serde_json::from_str(&mend_surrogates(json)).ok())
}

/// The code of a `\uXXXX` escape at the start of `rest`.
fn escape(rest: &str) -> Option<u32> {
    u32::from_str_radix(rest.strip_prefix("\\u")?.get(..4)?, 16).ok()
}

/// Replaces every `\uXXXX` escape of an unpaired surrogate. Backslashes only occur inside strings.
fn mend_surrogates(json: &str) -> String {
    let high = |c| (0xD800..0xDC00).contains(&c);
    let low = |c| (0xDC00..0xE000).contains(&c);
    let mut out = String::with_capacity(json.len());
    let mut rest = json;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let take = match escape(rest) {
            Some(c) if high(c) && rest.get(6..).and_then(escape).is_some_and(low) => 12,
            Some(c) if high(c) || low(c) => {
                out.push_str("\\ufffd");
                rest = &rest[6..];
                continue;
            }
            Some(_) => 6,
            // Any other escape: the backslash and what it escapes.
            None => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
        };
        out.push_str(&rest[..take]);
        rest = &rest[take..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_a_surrogate_pair_costs_a_character_not_the_reply() {
        let found = parse_json(r#"[{"name":"a\ud800b"},{"name":"\ude00 \ud83d\ude00 \\ud800"}]"#);
        let found = found.expect("parsed");
        assert_eq!(found[0]["name"], "a\u{fffd}b");
        assert_eq!(found[1]["name"], "\u{fffd} 😀 \\ud800");
        assert_eq!(parse_json("{"), None);
        assert_eq!(parse_json("\"\\"), None);
    }
}
