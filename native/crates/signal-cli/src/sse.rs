//! Server-sent events, for signal-cli's `GET /api/v1/events` (WHATWG "event stream
//! interpretation"), and how long to wait before connecting again.

use std::fmt;

#[derive(Clone, PartialEq, Eq)]
pub struct SseEvent {
    /// The `event:` field, "message" when absent. signal-cli uses "receive".
    pub kind: String,
    pub data: String,
    /// The last id after this event, carried over when the event gave none.
    pub last_event_id: String,
}

#[derive(Clone, PartialEq, Eq)]
pub enum SseItem {
    Event(SseEvent),
    /// A `retry:` field: how long to wait before reconnecting, in ms.
    Retry(u64),
    /// signal-cli's keep-alives.
    Comment(String),
}

impl fmt::Debug for SseEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SseEvent({} bytes)", self.data.len())
    }
}

impl fmt::Debug for SseItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Event(event) => event.fmt(f),
            Self::Retry(ms) => write!(f, "Retry({ms})"),
            Self::Comment(_) => f.write_str("Comment"),
        }
    }
}

/// Fed bytes in pieces of any size: a piece may end anywhere, also inside a character or between
/// `\r` and `\n`.
#[derive(Default)]
pub struct SseParser {
    line: Vec<u8>,
    data: String,
    has_data: bool,
    kind: String,
    last_event_id: String,
    /// The last byte was `\r`: a `\n` next belongs to it.
    after_cr: bool,
    /// Lines have been read: a byte-order mark now is part of the text.
    started: bool,
}

impl fmt::Debug for SseParser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SseParser")
    }
}

impl SseParser {
    pub fn new(last_event_id: &str) -> Self {
        Self {
            last_event_id: last_event_id.to_owned(),
            ..Self::default()
        }
    }

    pub fn last_event_id(&self) -> &str {
        &self.last_event_id
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Vec<SseItem> {
        let mut out = Vec::new();
        for &byte in bytes {
            let after_cr = std::mem::replace(&mut self.after_cr, byte == b'\r');
            match byte {
                b'\n' if after_cr => {}
                b'\n' | b'\r' => {
                    let line = std::mem::take(&mut self.line);
                    let line = String::from_utf8_lossy(&line);
                    let first = !std::mem::replace(&mut self.started, true);
                    let line = line
                        .strip_prefix('\u{feff}')
                        .filter(|_| first)
                        .unwrap_or(&line);
                    out.extend(self.process(line));
                }
                _ => self.line.push(byte),
            }
        }
        out
    }

    /// Drops a partial event: the connection dropped inside it.
    pub fn reset(&mut self) {
        *self = Self::new(&std::mem::take(&mut self.last_event_id));
    }

    fn process(&mut self, line: &str) -> Option<SseItem> {
        if line.is_empty() {
            return self.dispatch();
        }
        if let Some(comment) = line.strip_prefix(':') {
            return Some(SseItem::Comment(comment.to_owned()));
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => value.clone_into(&mut self.kind),
            "data" => {
                self.data.push_str(value);
                self.data.push('\n');
                self.has_data = true;
            }
            "id" if !value.contains('\0') => value.clone_into(&mut self.last_event_id),
            "retry" if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
                return Some(SseItem::Retry(value.parse().unwrap_or(u64::MAX)));
            }
            // Unknown fields are ignored.
            _ => {}
        }
        None
    }

    fn dispatch(&mut self) -> Option<SseItem> {
        let mut data = std::mem::take(&mut self.data);
        let kind = std::mem::take(&mut self.kind);
        if !std::mem::take(&mut self.has_data) {
            return None;
        }
        if data.ends_with('\n') {
            data.pop();
        }
        Some(SseItem::Event(SseEvent {
            kind: if kind.is_empty() {
                "message".to_owned()
            } else {
                kind
            },
            data,
            last_event_id: self.last_event_id.clone(),
        }))
    }
}

/// Exponential backoff with equal jitter: half the delay is fixed and half is `random` (from 0 up
/// to 1), so that a restarted daemon does not get every client back at once.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "delays are small, and never negative"
)]
pub fn backoff_delay(attempt: u32, base_ms: u64, max_ms: u64, random: f64) -> u64 {
    let factor = 1_u64.checked_shl(attempt).unwrap_or(u64::MAX);
    let half = base_ms.saturating_mul(factor).min(max_ms) as f64 / 2.0;
    (half + random * half).round() as u64
}

/// HTTP statuses that trying again cannot mend.
pub fn is_fatal_status(status: u16) -> bool {
    matches!(status, 400 | 401 | 403 | 404 | 405 | 421)
}
