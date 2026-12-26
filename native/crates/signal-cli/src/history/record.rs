//! Reading the archive's JSON.

use std::sync::LazyLock;

use serde_json::{Map, Value};
use snowdrop_core::error::{Error, ErrorKind, Result};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::text::{strip_bidi_controls, trim};
use snowdrop_domain::time::is_sent_time;

use crate::errors::failure;
use crate::media::decode_base64;
use crate::wire::MAX_SAFE_INTEGER;

pub(crate) type Record = Map<String, Value>;

static EMPTY: LazyLock<Record> = LazyLock::new(Record::new);

pub(crate) fn invalid(message: &str) -> Error {
    failure(ErrorKind::InvalidResponse, format!("History: {message}"))
}

/// The record under `key`, if there is one.
pub(crate) fn part<'a>(record: &'a Record, key: &str) -> Option<&'a Record> {
    record.get(key).and_then(Value::as_object)
}

/// The record under `key`, or an empty one.
pub(crate) fn part_or_empty<'a>(record: &'a Record, key: &str) -> &'a Record {
    part(record, key).unwrap_or(&EMPTY)
}

pub(crate) fn text<'a>(record: &'a Record, key: &str) -> &'a str {
    record.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Text without the controls that reorder what follows it.
pub(crate) fn clean(record: &Record, key: &str) -> String {
    strip_bidi_controls(text(record, key)).into_owned()
}

/// The words of a name that are there, as one.
pub(crate) fn name<const N: usize>(record: &Record, keys: [&str; N]) -> String {
    let joined: Vec<&str> = keys
        .iter()
        .map(|key| text(record, key))
        .filter(|part| !part.is_empty())
        .collect();
    strip_bidi_controls(trim(&joined.join(" "))).into_owned()
}

/// The records of the list under `key`.
pub(crate) fn records<'a>(record: &'a Record, key: &str) -> impl Iterator<Item = &'a Record> {
    record
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
}

fn integer(value: Option<&Value>) -> Result<u64> {
    let Some(value) = value else { return Ok(0) };
    value
        .as_str()
        .filter(|s| s.bytes().all(|b| b.is_ascii_digit()) && (*s == "0" || !s.starts_with('0')))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| invalid("invalid archive integer"))
}

/// A protobuf `uint64`, written as a string. An absent one is "0": proto3 leaves defaults out.
pub fn decimal(value: Option<&Value>) -> Result<String> {
    integer(value).map(|n| n.to_string())
}

pub(crate) fn decimal_of(record: &Record, key: &str) -> Result<String> {
    decimal(record.get(key))
}

/// A sent time, or `None` when the archive's number is none. These are the sender's own numbers,
/// so a nonsense one is skipped or replaced rather than refused.
pub fn sent_time(value: Option<&Value>) -> Result<Option<Millis>> {
    let number = integer(value)?;
    Ok(Millis::try_from(number).ok().filter(|&at| is_sent_time(at)))
}

/// A time that must be exact before it becomes one of ours.
pub(crate) fn timestamp(value: Option<&Value>) -> Result<Millis> {
    Millis::try_from(integer(value)?)
        .ok()
        .filter(|&at| is_safe(at))
        .ok_or_else(|| invalid("archive timestamp is out of range"))
}

#[allow(
    clippy::cast_precision_loss,
    reason = "compared with the limit of exactness"
)]
pub(crate) fn is_safe(number: i64) -> bool {
    (number as f64).abs() <= MAX_SAFE_INTEGER
}

/// A proto3 `uint32`. `absent` stands for a field left out.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "checked to be a whole number in range"
)]
pub fn uint32(value: Option<&Value>, absent: Option<u32>) -> Option<u32> {
    let Some(value) = value else { return absent };
    value
        .as_f64()
        .filter(|n| n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(n))
        .map(|n| n as u32)
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        for digit in [byte >> 4, byte & 0xf] {
            out.extend(char::from_digit(u32::from(digit), 16));
        }
    }
    out
}

/// A `bytes` field as hex, which is how signal-cli's calls name sticker packs. Only for plain
/// identifiers, never key material.
pub fn hex_bytes(value: Option<&Value>) -> Option<String> {
    let base64 = value?.as_str().filter(|s| !s.is_empty())?;
    decode_base64(base64).map(|bytes| hex(&bytes))
}

/// The archive's ACI bytes are real Signal identities, unlike its own recipient numbers.
pub fn backup_uuid(value: Option<&Value>) -> Option<String> {
    let bytes = decode_base64(value?.as_str()?)?;
    let bytes = match bytes.as_slice() {
        [0, rest @ ..] if rest.len() == 16 => rest,
        all => all,
    };
    (bytes.len() == 16).then(|| {
        let hex = hex(bytes);
        [
            &hex[..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..],
        ]
        .join("-")
    })
}
