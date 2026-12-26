//! A data message's visible content.
//!
//! What cannot be shown (view-once media, payments, shared contacts) becomes an italic note, so a
//! chat never has unseen gaps.

use indexmap::IndexSet;
use snowdrop_domain::body_limit::cap_message;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::limits::{
    MAX_ATTACHMENTS, MAX_RECEIVED_PREVIEWS, MAX_RECEIVED_QUOTE_ATTACHMENTS,
};
use snowdrop_domain::message::{
    Attachment, BodyRange, CustomEmojiDelivery, LinkPreview, Message, MessageKind, MessageStatus,
    PollContent, Quote, QuotedAttachment, RangeKind, StickerContent, SystemAction, TextStyle,
};
use snowdrop_domain::text::{graphemes, strip_bidi_controls, utf16_len};
use snowdrop_domain::{ContactId, ConversationId, MessageId};

use super::ranges::{body_ranges, sort_ranges};
use crate::wire;

/// Most unshown file ids one message keeps: a sender chooses how many it names.
const MAX_UNSHOWN_ATTACHMENT_IDS: usize = 100;
/// Signal Desktop's limit for a question it receives, above what it sends.
const POLL_QUESTION_RECEIVE_GRAPHEMES: usize = 200;
const POLL_OPTION_GRAPHEMES: usize = 100;
const POLL_OPTIONS: std::ops::RangeInclusive<usize> = 2..=10;

pub(crate) struct Meta<'a> {
    pub chat: &'a ConversationId,
    pub author: &'a str,
    pub sent_at: Millis,
    pub received_at: Millis,
    /// Sent from this account, on whichever device: its timer is already running. Someone else's
    /// starts when the user reads it.
    pub own: bool,
    /// Where an own message's timer starts.
    pub timer_start: Millis,
}

fn clean(text: &str) -> String {
    strip_bidi_controls(text).into_owned()
}

fn filled(text: Option<&String>) -> Option<&String> {
    text.filter(|t| !t.is_empty())
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "checked to be a whole number in range"
)]
fn size(value: f64) -> Option<u64> {
    (value.fract() == 0.0 && (0.0..=wire::MAX_SAFE_INTEGER).contains(&value))
        .then_some(value as u64)
}

fn side(value: f64) -> Option<u32> {
    size(value)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n > 0)
}

/// `fallback` names an attachment signal-cli gave no id.
pub(crate) fn to_attachment(a: &wire::Attachment, fallback: impl FnOnce() -> String) -> Attachment {
    Attachment {
        id: a.id.clone().unwrap_or_else(fallback),
        content_type: a.content_type_or_default(),
        // Also the name a download gets, so no bidi controls.
        file_name: a.filename.as_deref().map(clean),
        size: a.size.and_then(size),
        width: a.width.and_then(side),
        height: a.height.and_then(side),
        voice_note: a.is_voice_note == Some(true),
        client_uuid: filled(a.client_uuid.as_ref()).cloned(),
        digest: filled(a.digest.as_ref()).cloned(),
        ..Attachment::default()
    }
}

pub(crate) fn link_previews(
    previews: &[wire::Preview],
    author: &str,
    sent_at: Millis,
) -> Vec<LinkPreview> {
    let text = |t: Option<&String>| filled(t).map(|t| clean(t));
    previews
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.url.is_empty())
        .take(MAX_RECEIVED_PREVIEWS)
        .map(|(at, p)| LinkPreview {
            url: p.url.clone(),
            title: text(p.title.as_ref()),
            description: text(p.description.as_ref()),
            image: p
                .image
                .as_ref()
                .map(|image| to_attachment(image, || format!("{author}:{sent_at}:preview:{at}"))),
        })
        .collect()
}

fn describe_content_type(content_type: &str) -> &'static str {
    match content_type.split_once('/').map(|(kind, _)| kind) {
        Some("image") => "Photo",
        Some("video") => "Video",
        Some("audio") => "Audio",
        _ => "Attachment",
    }
}

fn to_quote(q: &wire::Quote, resolve: &dyn Fn(&str) -> String) -> Option<Quote> {
    let author = wire::address(
        q.author_uuid.as_ref(),
        q.author_number.as_ref(),
        q.author.as_ref(),
    );
    let author = author.filter(|a| !a.is_empty())?;
    let mut text = q.text.clone().unwrap_or_default();
    let ranges = body_ranges(&text, &q.text_styles, &q.mentions, resolve);
    let files = &q.attachments[..q.attachments.len().min(MAX_RECEIVED_QUOTE_ATTACHMENTS)];
    if let (true, Some(first)) = (text.is_empty(), files.first()) {
        text = filled(first.filename.as_ref()).map_or_else(
            || describe_content_type(&first.content_type_or_default()).to_owned(),
            |name| clean(name),
        );
    }
    let attachments: Vec<QuotedAttachment> = files
        .iter()
        .map(|a| QuotedAttachment {
            content_type: a.content_type_or_default(),
            file_name: filled(a.filename.as_ref()).map(|name| clean(name)),
        })
        .collect();
    Some(Quote {
        author_id: ContactId::from(resolve(author)),
        sent_at: q.id.0,
        text,
        ranges: (!ranges.is_empty()).then_some(ranges),
        attachments: (!attachments.is_empty()).then_some(attachments),
        sticker: None,
    })
}

/// Files signal-cli downloaded for this message that nothing shows: every thumbnail of its quote and
/// the picture of each shared contact. Kept so that they are deleted with the message.
fn unshown_attachment_ids(data: &wire::DataMessage) -> Vec<String> {
    let thumbnails = data
        .quote
        .iter()
        .flat_map(|q| &q.attachments)
        .filter_map(|a| a.thumbnail.as_ref()?.id.as_ref());
    let pictures = data
        .contacts
        .iter()
        .filter_map(|c| c.avatar.as_ref()?.attachment.as_ref()?.id.as_ref());
    let ids: IndexSet<&String> = thumbnails
        .chain(pictures)
        .filter(|id| !id.is_empty())
        .collect();
    ids.into_iter()
        .take(MAX_UNSHOWN_ATTACHMENT_IDS)
        .cloned()
        .collect()
}

/// `None` for a poll Signal Desktop would refuse outright, which is never shown as a poll.
fn to_poll(create: &wire::PollCreate) -> Option<PollContent> {
    let question = clean(&create.question);
    let options: Vec<String> = create.options.iter().map(|o| clean(o)).collect();
    let too_long = |text: &str, limit: usize| graphemes(text).nth(limit).is_some();
    let fine = !question.is_empty()
        && !too_long(&question, POLL_QUESTION_RECEIVE_GRAPHEMES)
        && POLL_OPTIONS.contains(&options.len())
        && options
            .iter()
            .all(|o| !o.is_empty() && !too_long(o, POLL_OPTION_GRAPHEMES));
    fine.then(|| PollContent {
        question,
        options,
        allow_multiple: create.allow_multiple == Some(true),
        ended: false,
        ended_at: None,
        votes: Vec::new(),
    })
}

/// Appends an italic note about something that cannot be shown.
fn with_note(body: &mut String, ranges: &mut Vec<BodyRange>, note: &str) {
    if !body.is_empty() {
        body.push('\n');
    }
    let units = |text: &str| i64::try_from(utf16_len(text)).unwrap_or(i64::MAX);
    ranges.push(BodyRange {
        start: units(body),
        length: units(note),
        kind: RangeKind::Style(TextStyle::Italic),
    });
    body.push_str(note);
    sort_ranges(ranges);
}

fn shared_contact_note(contact: &wire::SharedContact) -> String {
    let name = contact.name.as_ref();
    let nickname = name.and_then(|n| n.nickname.clone());
    let name = nickname.or_else(|| {
        let full: Vec<&str> = name
            .into_iter()
            .flat_map(|n| [n.given.as_deref(), n.family.as_deref()])
            .flatten()
            .filter(|part| !part.is_empty())
            .collect();
        if full.is_empty() {
            contact.organization.clone()
        } else {
            Some(full.join(" "))
        }
    });
    match filled(name.as_ref()) {
        Some(name) => format!("Shared a contact: {}", clean(name)),
        None => "Shared a contact.".to_owned(),
    }
}

fn unsupported_notes(data: &wire::DataMessage) -> impl Iterator<Item = String> {
    let view_once = (data.view_once == Some(true))
        .then(|| "View-once media — open it on your phone.".to_owned());
    let payment = data
        .payment
        .is_some()
        .then(|| "Sent a payment — view it on your phone.".to_owned());
    view_once
        .into_iter()
        .chain(payment)
        .chain(data.contacts.iter().map(shared_contact_note))
}

fn to_sticker(sticker: &wire::Sticker) -> Option<StickerContent> {
    let id = size(sticker.sticker_id).and_then(|n| u32::try_from(n).ok())?;
    Some(StickerContent {
        pack_id: sticker.pack_id.clone(),
        sticker_id: id,
        emoji: None,
        url: None,
        backup_attachment: None,
    })
}

/// The visible message, or `None` when there is nothing to show (a profile key, an end of session,
/// an empty transcript).
pub(crate) fn build_message(
    data: &wire::DataMessage,
    meta: &Meta<'_>,
    resolve: &dyn Fn(&str) -> String,
) -> Option<Message> {
    let &Meta {
        author, sent_at, ..
    } = meta;
    let mut body = data.message.clone().unwrap_or_default();
    let mut ranges = body_ranges(&body, &data.text_styles, &data.mentions, resolve);

    let poll = data.poll_create.as_ref().and_then(to_poll);
    if data.poll_create.is_some() && poll.is_none() {
        with_note(&mut body, &mut ranges, "This poll can't be shown.");
    }
    for note in unsupported_notes(data) {
        with_note(&mut body, &mut ranges, &note);
    }

    // View-once media must be neither kept nor shown.
    let view_once = data.view_once == Some(true);
    let kept = |all: bool| if view_once || !all { 0 } else { usize::MAX };
    let attachments: Vec<Attachment> = data
        .attachments
        .iter()
        .take(kept(true).min(MAX_ATTACHMENTS))
        .enumerate()
        .map(|(at, a)| to_attachment(a, || format!("{author}:{sent_at}:{at}")))
        .collect();
    let quote = data.quote.as_ref().and_then(|q| to_quote(q, resolve));
    let custom_emoji: Vec<CustomEmojiDelivery> = data
        .custom_emoji
        .iter()
        .take(kept(true))
        .enumerate()
        .filter(|(_, e)| !e.name.is_empty())
        .map(|(at, e)| CustomEmojiDelivery {
            name: e.name.clone(),
            attachment: to_attachment(&e.attachment, || format!("{author}:{sent_at}:emoji:{at}")),
        })
        .collect();
    let previews = if view_once {
        Vec::new()
    } else {
        link_previews(&data.previews, author, sent_at)
    };
    let sticker = data
        .sticker
        .as_ref()
        .filter(|_| !view_once)
        .and_then(to_sticker);

    if body.is_empty()
        && attachments.is_empty()
        && quote.is_none()
        && sticker.is_none()
        && poll.is_none()
    {
        return None;
    }

    let mut message = Message::new(meta.chat.clone(), ContactId::from(author), sent_at);
    message.received_at = meta.received_at;
    message.status = if meta.own {
        MessageStatus::Sent
    } else {
        MessageStatus::Read
    };
    message.body = body;
    message.ranges = ranges;
    message.attachments = attachments;
    message.quote = quote;
    message.custom_emoji = (!custom_emoji.is_empty()).then_some(custom_emoji);
    message.previews = (!previews.is_empty()).then_some(previews);
    message.sticker = sticker;
    message.poll = poll;
    let unshown = unshown_attachment_ids(data);
    message.unshown_attachment_ids = (!unshown.is_empty()).then_some(unshown);
    message.view_once = view_once;
    let lifetime = data
        .expires_in_seconds
        .as_ref()
        .map_or(0, |s| i64::from(s.0))
        * 1000;
    // Someone else's message records only how long it lasts, so that one that sat unread, or
    // arrived while the app was closed, is never lost unseen.
    if lifetime > 0 {
        if meta.own {
            message.expires_at = Some(meta.timer_start + lifetime);
        } else {
            message.expires_after_read_ms = Some(lifetime);
        }
    }
    cap_message(&mut message);
    Some(message)
}

/// A one-line system message. `kind` keeps its id apart from a real message of the same author and
/// time.
pub(crate) fn system_message(
    chat: ConversationId,
    author: &str,
    received_at: Millis,
    sent_at: Millis,
    text: String,
    kind: &str,
    action: Option<SystemAction>,
) -> Message {
    let author = ContactId::from(author);
    let mut message = Message::new(chat, author.clone(), sent_at);
    message.id = MessageId::system(&author, sent_at, kind);
    message.received_at = received_at;
    message.status = MessageStatus::Sent;
    message.kind = MessageKind::System;
    message.system_text = Some(text);
    message.system_action = action;
    message
}

/// A system message of our own making, with no action behind it.
pub(crate) fn system_line(
    chat: ConversationId,
    author: &str,
    received_at: Millis,
    sent_at: Millis,
    text: String,
    kind: &str,
) -> Message {
    system_message(chat, author, received_at, sent_at, text, kind, None)
}
