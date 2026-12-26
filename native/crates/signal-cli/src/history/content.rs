//! The kinds of history that are not an ordinary message. Those whose actions only the phone has
//! stay visible as text.

use snowdrop_core::error::Result;
use snowdrop_domain::text::graphemes;

use super::record::{
    Record, clean, hex_bytes, part, part_or_empty, records, text, timestamp, uint32,
};

const POLL_OPTIONS: std::ops::RangeInclusive<usize> = 2..=10;
const POLL_OPTION_GRAPHEMES: usize = 100;

pub(crate) struct Sticker<'a> {
    pub pack_id: String,
    pub id: u32,
    pub emoji: Option<String>,
    /// The archive's own copy of the picture, as a fallback.
    pub data: Option<&'a Record>,
}

#[derive(Default)]
pub(crate) struct Content<'a> {
    pub body: String,
    /// The record that holds the reactions.
    pub reactions: Option<&'a Record>,
    pub system: bool,
    pub formatted: Option<&'a Record>,
    pub sticker: Option<Sticker<'a>>,
    pub long_text: Option<&'a Record>,
    /// A poll Signal would show; its votes still name archive recipients.
    pub poll: Option<&'a Record>,
}

fn said(body: impl Into<String>, reactions: &Record) -> Content<'_> {
    Content {
        body: body.into(),
        reactions: Some(reactions),
        ..Content::default()
    }
}

/// The values of these keys that have text, each without bidi controls.
fn parts(record: &Record, keys: &[&str]) -> Vec<String> {
    keys.iter()
        .map(|key| clean(record, key))
        .filter(|part| !part.is_empty())
        .collect()
}

fn shared_contact(message: &Record) -> Content<'_> {
    let contact = part_or_empty(message, "contact");
    let name = part_or_empty(contact, "name");
    let mut display = clean(name, "nickname");
    if display.is_empty() {
        let keys = ["prefix", "givenName", "middleName", "familyName", "suffix"];
        display = parts(name, &keys).join(" ");
    }
    let first = if display.is_empty() {
        "Shared a contact.".to_owned()
    } else {
        format!("Shared a contact: {display}")
    };
    let values = |key| records(contact, key).map(|entry| clean(entry, "value"));
    let street = [
        "street",
        "pobox",
        "neighborhood",
        "city",
        "region",
        "postcode",
        "country",
    ];
    let details = std::iter::once(clean(contact, "organization"))
        .chain(values("number"))
        .chain(values("email"))
        .chain(records(contact, "address").map(|a| parts(a, &street).join(", ")))
        .filter(|line| !line.is_empty());
    let body: Vec<String> = std::iter::once(first).chain(details).collect();
    said(body.join("\n"), message)
}

fn sticker(message: &Record) -> Content<'_> {
    let sticker = part_or_empty(message, "sticker");
    let emoji = Some(clean(sticker, "emoji")).filter(|e| !e.is_empty());
    // Only the pack's id is taken, never its key.
    let pack_id = hex_bytes(sticker.get("packId"));
    let sticker_id = uint32(sticker.get("stickerId"), Some(0));
    match (pack_id, sticker_id) {
        (Some(pack_id), Some(sticker_id)) => Content {
            reactions: Some(message),
            sticker: Some(Sticker {
                pack_id,
                id: sticker_id,
                emoji,
                data: part(sticker, "data"),
            }),
            ..Content::default()
        },
        _ => said(
            emoji.unwrap_or_else(|| "Sent a sticker.".to_owned()),
            message,
        ),
    }
}

fn poll(poll: &Record) -> Content<'_> {
    let question = clean(poll, "question");
    let options: Vec<String> = records(poll, "options")
        .map(|option| clean(option, "option"))
        .collect();
    let shown = !question.is_empty()
        && POLL_OPTIONS.contains(&options.len())
        && options
            .iter()
            .all(|o| !o.is_empty() && graphemes(o).nth(POLL_OPTION_GRAPHEMES).is_none());
    if shown {
        return Content {
            reactions: Some(poll),
            poll: Some(poll),
            ..Content::default()
        };
    }
    let closed = if poll.get("hasEnded").and_then(serde_json::Value::as_bool) == Some(true) {
        "Poll closed."
    } else {
        "Vote on your phone."
    };
    let lines: Vec<String> = std::iter::once(format!("Poll: {question}"))
        .chain(options.iter().map(|option| format!("• {option}")))
        .chain([closed.to_owned()])
        .collect();
    said(lines.join("\n"), poll)
}

fn story_reply(reply: &Record) -> Option<Content<'_>> {
    if let Some(answer) = part(reply, "textReply") {
        let formatted = part_or_empty(answer, "text");
        return Some(Content {
            formatted: Some(formatted),
            long_text: part(answer, "longText"),
            ..said(text(formatted, "body"), reply)
        });
    }
    let emoji = text(reply, "emoji");
    (!emoji.is_empty()).then(|| said(format!("Story reaction: {emoji}"), reply))
}

/// `None` for a kind with nothing to show.
pub(crate) fn additional_content(item: &Record) -> Result<Option<Content<'_>>> {
    let note = |body: &str| Content {
        body: body.to_owned(),
        ..Content::default()
    };
    Ok(if let Some(message) = part(item, "contactMessage") {
        Some(shared_contact(message))
    } else if let Some(message) = part(item, "stickerMessage") {
        Some(sticker(message))
    } else if let Some(message) = part(item, "poll") {
        Some(poll(message))
    } else if let Some(reply) = part(item, "directStoryReplyMessage") {
        story_reply(reply)
    } else if part(item, "paymentNotification").is_some() {
        Some(note("Sent a payment — view it on your phone."))
    } else if part(item, "giftBadge").is_some() {
        Some(note("Sent a gift badge — view it on your phone."))
    } else if let Some(update) = part(item, "updateMessage") {
        describe_update(update)?.map(|body| Content {
            system: true,
            ..note(&body)
        })
    } else {
        None
    })
}

fn simple_update(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "JOINED_SIGNAL" => "Joined Signal.",
        "IDENTITY_UPDATE" => "Safety number changed.",
        "IDENTITY_VERIFIED" => "Safety number marked verified.",
        "IDENTITY_DEFAULT" => "Safety number marked unverified.",
        "CHANGE_NUMBER" => "Phone number changed.",
        "RELEASE_CHANNEL_DONATION_REQUEST" => "Signal donation request.",
        "END_SESSION" => "Secure session reset.",
        "CHAT_SESSION_REFRESH" => "Secure session refreshed.",
        "BAD_DECRYPT" => "A message could not be decrypted.",
        "PAYMENTS_ACTIVATED" => "Payments activated.",
        "PAYMENT_ACTIVATION_REQUEST" => "Payments activation requested.",
        "UNSUPPORTED_PROTOCOL_MESSAGE" => "Message requires a newer Signal version.",
        "REPORTED_SPAM" => "Reported as spam.",
        "BLOCKED" => "Contact blocked.",
        "UNBLOCKED" => "Contact unblocked.",
        "MESSAGE_REQUEST_ACCEPTED" => "Message request accepted.",
        _ => return None,
    })
}

/// The line for a changed timer the archive gives in milliseconds.
fn timer_line(update: &Record) -> Result<String> {
    let millis = timestamp(update.get("expiresInMs"))?;
    Ok(match u32::try_from(millis / 1000) {
        Ok(seconds) if millis % 1000 == 0 => {
            snowdrop_domain::group_lines::timer_sentence(None, seconds)
        }
        _ => {
            #[allow(clippy::cast_precision_loss, reason = "a safe integer is exact")]
            let seconds = millis as f64 / 1000.0;
            format!("Disappearing messages were set to {seconds} seconds.")
        }
    })
}

fn call_line(call: &Record) -> String {
    let kind = if text(call, "type") == "VIDEO_CALL" {
        "video"
    } else {
        "voice"
    };
    let state = text(call, "state");
    let prefix = if state.starts_with("MISSED") {
        "Missed"
    } else if state == "NOT_ACCEPTED" {
        "Unanswered"
    } else if text(call, "direction") == "OUTGOING" {
        "Outgoing"
    } else {
        "Incoming"
    };
    format!("{prefix} {kind} call.")
}

fn group_change_line(change: &Record) -> Result<String> {
    let line = if let Some(update) = part(change, "groupNameUpdate") {
        match clean(update, "newGroupName") {
            name if name.is_empty() => "Group name removed.".to_owned(),
            name => format!("Group name changed to {name}."),
        }
    } else if let Some(update) = part(change, "groupExpirationTimerUpdate") {
        timer_line(update)?
    } else if part(change, "groupCreationUpdate").is_some() {
        "Group created.".to_owned()
    } else if let Some(update) = part(change, "groupAvatarUpdate") {
        if update
            .get("wasRemoved")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        {
            "Group photo removed.".to_owned()
        } else {
            "Group photo changed.".to_owned()
        }
    } else if let Some(update) = part(change, "groupDescriptionUpdate") {
        match clean(update, "newDescription") {
            text if text.is_empty() => "Group description removed.".to_owned(),
            text => format!("Group description changed: {text}"),
        }
    } else {
        "Group settings or membership changed.".to_owned()
    };
    Ok(line)
}

fn describe_update(update: &Record) -> Result<Option<String>> {
    let fixed = |line: &str| Some(line.to_owned());
    Ok(if let Some(simple) = part(update, "simpleUpdate") {
        simple_update(text(simple, "type")).map(str::to_owned)
    } else if let Some(change) = part(update, "expirationTimerChange") {
        Some(timer_line(change)?)
    } else if let Some(change) = part(update, "profileChange") {
        let previous = clean(change, "previousName");
        let next = clean(change, "newName");
        Some(if previous.is_empty() || next.is_empty() {
            "Profile name changed.".to_owned()
        } else {
            format!("{previous} changed their profile name to {next}.")
        })
    } else if let Some(call) = part(update, "individualCall") {
        Some(call_line(call))
    } else if let Some(call) = part(update, "groupCall") {
        fixed(if text(call, "state").starts_with("MISSED") {
            "Missed group call."
        } else {
            "Group call."
        })
    } else if let Some(change) = part(update, "groupChange") {
        let lines = records(change, "updates")
            .map(group_change_line)
            .collect::<Result<Vec<_>>>()?;
        if lines.is_empty() {
            fixed("Group updated.")
        } else {
            Some(lines.join("\n"))
        }
    } else if part(update, "threadMerge").is_some() {
        fixed("Conversation history merged after a phone number change.")
    } else if part(update, "sessionSwitchover").is_some() {
        fixed("Secure conversation switched to a new session.")
    } else if part(update, "learnedProfileChange").is_some() {
        fixed("Profile information updated.")
    } else if part(update, "pollTerminate").is_some() {
        fixed("Poll closed.")
    } else if part(update, "pinMessage").is_some() {
        fixed("A message was pinned.")
    } else {
        None
    })
}
