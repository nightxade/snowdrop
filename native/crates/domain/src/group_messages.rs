//! A window of messages in timeline order as the flat rows a list draws: one per message, with
//! dividers between. Rows name messages by id, so a reaction or edit redraws one row.

use std::borrow::Borrow;

use jiff::tz::TimeZone;
use serde::Serialize;

use crate::ids::{ContactId, MessageId, Millis, Seq};
use crate::message::{Message, MessageKind};
use crate::time::{MINUTE, day_key};

pub const DEFAULT_GROUP_GAP_MS: Millis = 7 * MINUTE;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum RenderItem<'a> {
    DayDivider {
        key: String,
        at: Millis,
    },
    NewDivider {
        key: &'static str,
        /// Its place follows the unread run, not one message, so it cannot anchor the list.
        floating: bool,
    },
    System {
        key: &'a str,
        id: &'a MessageId,
    },
    Message {
        key: &'a str,
        id: &'a MessageId,
        author_id: &'a ContactId,
        /// It continues the author's group: no avatar or name.
        continuation: bool,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct GroupOptions<'a> {
    /// The longest pause inside one group.
    pub gap_ms: Millis,
    /// `seq` of the last message read when the chat was opened; `None` for no "new" divider.
    pub read_cursor: Option<Seq>,
    /// Own messages are never new.
    pub self_id: Option<&'a ContactId>,
}

impl Default for GroupOptions<'_> {
    fn default() -> Self {
        Self {
            gap_ms: DEFAULT_GROUP_GAP_MS,
            read_cursor: None,
            self_id: None,
        }
    }
}

/// Whether the "new messages" divider can sit above this message. A deleted one does not count: a
/// divider above a placeholder alone would point at nothing.
pub fn starts_new_divider(message: &Message, options: &GroupOptions<'_>) -> bool {
    options
        .read_cursor
        .zip(message.seq)
        .is_some_and(|(read, seq)| seq > read)
        && options.self_id != Some(&message.author_id)
        && message.kind == MessageKind::Normal
        && !message.deleted
}

/// A row's key, which survives a pending id becoming the real one.
pub fn message_key(message: &Message) -> &str {
    message
        .nonce
        .as_deref()
        .unwrap_or_else(|| message.id.as_str())
}

/// `messages` must be in timeline order.
pub fn group_messages<'a, M: Borrow<Message>>(
    messages: &'a [M],
    options: &GroupOptions<'_>,
    zone: &TimeZone,
) -> Vec<RenderItem<'a>> {
    let mut items = Vec::with_capacity(messages.len() + 2);
    let mut previous: Option<&Message> = None;
    let mut previous_day = None;
    let mut new_divider_placed = false;
    // Set when something between two messages breaks the group.
    let mut broken = true;

    for message in messages.iter().map(Borrow::borrow) {
        let key = message_key(message);
        let day = day_key(message.sent_at, zone);
        if previous_day.as_ref() != Some(&day) {
            // Keyed by the first message too: skewed clocks can revisit a day.
            items.push(RenderItem::DayDivider {
                key: format!("day-{day}-{key}"),
                at: message.sent_at,
            });
            previous_day = Some(day);
            broken = true;
        }
        if !new_divider_placed && starts_new_divider(message, options) {
            items.push(RenderItem::NewDivider {
                key: "new-divider",
                floating: true,
            });
            new_divider_placed = true;
            broken = true;
        }
        if message.kind == MessageKind::System {
            items.push(RenderItem::System {
                key,
                id: &message.id,
            });
            previous = Some(message);
            broken = true;
            continue;
        }
        // A negative gap is clock skew, not one burst; a reply gets its own header.
        let continuation = !broken
            && message.quote.is_none()
            && previous.is_some_and(|previous| {
                let gap = message.sent_at.saturating_sub(previous.sent_at);
                previous.kind == MessageKind::Normal
                    && previous.author_id == message.author_id
                    && (0..=options.gap_ms).contains(&gap)
            });
        items.push(RenderItem::Message {
            key,
            id: &message.id,
            author_id: &message.author_id,
            continuation,
        });
        previous = Some(message);
        broken = false;
    }
    items
}
