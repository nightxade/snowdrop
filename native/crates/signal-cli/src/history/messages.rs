//! One `ChatItem` of the archive as a message.

use std::fmt;

use indexmap::IndexMap;
use serde_json::Value;
use snowdrop_core::error::Result;
use snowdrop_domain::body_limit::cap_message;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::limits::{
    MAX_ATTACHMENTS, MAX_RECEIVED_PREVIEWS, MAX_RECEIVED_QUOTE_ATTACHMENTS,
};
use snowdrop_domain::message::{
    Attachment, BodyRange, LinkPreview, MAX_BODY_RANGES, Message, MessageKind, MessageStatus,
    PollContent, PollVote, Quote, QuotedAttachment, RangeKind, Reaction, StickerContent,
};
use snowdrop_domain::message_ops::MAX_REACTIONS_PER_MESSAGE;
use snowdrop_domain::reaction_emoji::is_reaction_emoji;
use snowdrop_domain::text::{lowercase, utf16_len};
use snowdrop_domain::{ContactId, MessageId};

use super::content::{Content, additional_content};
use super::directory::BackupDirectory;
use super::record::{
    Record, backup_uuid, clean, decimal_of, is_safe, part, part_or_empty, records, sent_time, text,
    timestamp, uint32,
};
use crate::normalise::ranges::sort_ranges;
use crate::normalise::style_from_wire;
use crate::wire::MAX_EXPIRE_SECONDS;

/// One entry of a chat and what is needed to read it.
#[derive(Clone, Copy)]
pub struct BackupItem<'a> {
    pub archive_id: &'a str,
    pub cursor: &'a str,
    pub item: &'a Value,
    pub directory: &'a BackupDirectory,
    pub now: Millis,
}

impl fmt::Debug for BackupItem<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BackupItem")
    }
}

fn flag(record: &Record, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool) == Some(true)
}

fn body_ranges(value: &Record) -> Vec<BodyRange> {
    let length_of_body = u64::try_from(utf16_len(text(value, "body"))).unwrap_or(u64::MAX);
    let mut ranges: Vec<BodyRange> = records(value, "bodyRanges")
        .filter_map(|range| {
            let start = match range.get("start") {
                None | Some(Value::Null) => 0,
                start => uint32(start, None)?,
            };
            let length = uint32(range.get("length"), None).filter(|&n| n > 0)?;
            if u64::from(start) + u64::from(length) > length_of_body {
                return None;
            }
            let kind = if let Some(id) = backup_uuid(range.get("mentionAci")) {
                RangeKind::Mention(ContactId::from(id))
            } else {
                let style = lowercase(text(range, "style"));
                // Only the archive's own spelling of a style, in either case.
                RangeKind::Style(style_from_wire(&style).filter(|_| style.is_ascii())?)
            };
            Some(BodyRange {
                start: start.into(),
                length: length.into(),
                kind,
            })
        })
        .collect();
    if ranges.len() > MAX_BODY_RANGES {
        // Mentions first, as for live messages: a hostile archive cannot push them out.
        ranges.sort_by_key(|r| r.mention().is_none());
        ranges.truncate(MAX_BODY_RANGES);
        sort_ranges(&mut ranges);
    }
    ranges
}

fn author<'a>(
    record: &Record,
    key: &str,
    directory: &'a BackupDirectory,
) -> Result<Option<&'a ContactId>> {
    Ok(directory.author(&decimal_of(record, key)?))
}

/// Single emoji from known people, a bounded number of them, as on the live path.
fn reactions(
    holder: Option<&Record>,
    directory: &BackupDirectory,
    now: Millis,
) -> Result<Vec<Reaction>> {
    let mut found = Vec::new();
    for reaction in holder.into_iter().flat_map(|h| records(h, "reactions")) {
        let from = author(reaction, "authorId", directory)?;
        let emoji = text(reaction, "emoji");
        let Some(from) = from.filter(|_| is_reaction_emoji(emoji)) else {
            continue;
        };
        found.push(Reaction {
            emoji: emoji.to_owned(),
            author_id: from.clone(),
            at: sent_time(reaction.get("sentTimestamp"))?.unwrap_or(now),
        });
    }
    found.truncate(MAX_REACTIONS_PER_MESSAGE);
    Ok(found)
}

fn content_type(record: &Record) -> String {
    match text(record, "contentType") {
        "" => "application/octet-stream".to_owned(),
        kind => kind.to_owned(),
    }
}

fn filled(value: String) -> Option<String> {
    Some(value).filter(|v| !v.is_empty())
}

fn quote(standard: &Record, directory: &BackupDirectory) -> Result<Option<Quote>> {
    let Some(value) = part(standard, "quote") else {
        return Ok(None);
    };
    if value.get("targetSentTimestamp").is_none() {
        return Ok(None);
    }
    let from = author(value, "authorId", directory)?;
    let sent_at = sent_time(value.get("targetSentTimestamp"))?;
    let (Some(from), Some(sent_at)) = (from, sent_at) else {
        return Ok(None);
    };
    let mut quote = Quote {
        author_id: from.clone(),
        sent_at,
        text: "View-once media".to_owned(),
        ranges: None,
        attachments: None,
        sticker: None,
    };
    // A quoted view-once message must show neither thumbnail nor caption.
    if text(value, "type") != "VIEW_ONCE" {
        let body = part_or_empty(value, "text");
        text(body, "body").clone_into(&mut quote.text);
        quote.ranges = Some(body_ranges(body));
        quote.attachments = Some(
            records(value, "attachments")
                .take(MAX_RECEIVED_QUOTE_ATTACHMENTS)
                .map(|a| QuotedAttachment {
                    content_type: content_type(a),
                    file_name: filled(clean(a, "fileName")),
                })
                .collect(),
        );
    }
    Ok(Some(quote))
}

/// Only what is needed to show a file; its download keys stay in signal-cli.
fn attachment(pointer: &Record, id: String) -> Attachment {
    let locator = part_or_empty(pointer, "locatorInfo");
    let side = |key| uint32(pointer.get(key), None).filter(|&n| n > 0);
    Attachment {
        id,
        content_type: content_type(pointer),
        // Also the name a download gets, so no bidi controls.
        file_name: filled(clean(pointer, "fileName")),
        blurhash: filled(text(pointer, "blurHash").to_owned()),
        digest: filled(text(locator, "encryptedDigest").to_owned()),
        size: uint32(locator.get("size"), None).map(u64::from),
        width: side("width"),
        height: side("height"),
        ..Attachment::default()
    }
}

/// An entry of a message's files: the pointer, and what the message says about it.
fn listed_attachment(entry: &Record, id: String) -> Option<Attachment> {
    let mut file = attachment(part(entry, "pointer")?, id);
    let marker = entry.get("flag");
    file.voice_note = marker.and_then(Value::as_str) == Some("VOICE_MESSAGE")
        || marker.and_then(Value::as_f64) == Some(1.0);
    // What a synced single-file delete names it by, with the digest.
    file.client_uuid = filled(text(entry, "clientUuid").to_owned());
    Some(file)
}

/// A message too long for one frame carries the rest as a file.
fn long_text(pointer: &Record, id: String) -> Attachment {
    let mut file = attachment(pointer, id);
    if text(pointer, "fileName").is_empty() {
        file.file_name = Some("message.txt".to_owned());
    }
    file
}

fn link_previews(standard: &Record, place: &str) -> Vec<LinkPreview> {
    records(standard, "linkPreview")
        .enumerate()
        .filter(|(_, entry)| !text(entry, "url").is_empty())
        .take(MAX_RECEIVED_PREVIEWS)
        .map(|(index, entry)| LinkPreview {
            url: text(entry, "url").to_owned(),
            title: filled(clean(entry, "title")),
            description: filled(clean(entry, "description")),
            image: part(entry, "image")
                .map(|image| attachment(image, format!("{place}:preview:{index}"))),
        })
        .collect()
}

/// The archive lists each option's voters. A voter's answer is every option they are under, and
/// their vote count orders it against votes that arrive live afterwards.
fn backup_poll(poll: &Record, directory: &BackupDirectory) -> Result<PollContent> {
    let mut voters: IndexMap<&ContactId, PollVote> = IndexMap::new();
    for (index, option) in records(poll, "options").enumerate() {
        for vote in records(option, "votes") {
            let Some(voter) = author(vote, "voterId", directory)? else {
                continue;
            };
            let entry = voters.entry(voter).or_insert_with(|| PollVote {
                voter_id: voter.clone(),
                option_indexes: Vec::new(),
                vote_count: 0,
                at: 0,
            });
            entry.option_indexes.push(index);
            let count = uint32(vote.get("voteCount"), Some(0)).unwrap_or(0);
            entry.vote_count = entry.vote_count.max(count);
        }
    }
    let allow_multiple = flag(poll, "allowMultiple");
    Ok(PollContent {
        question: clean(poll, "question"),
        options: records(poll, "options")
            .map(|option| clean(option, "option"))
            .collect(),
        allow_multiple,
        ended: flag(poll, "hasEnded"),
        ended_at: None,
        // Signal takes no vote for two options of a single-choice poll.
        votes: voters
            .into_values()
            .filter(|v| allow_multiple || v.option_indexes.len() <= 1)
            .collect(),
    })
}

fn status(item: &Record) -> MessageStatus {
    let Some(outgoing) = part(item, "outgoing") else {
        return MessageStatus::Read;
    };
    let any = |key| records(outgoing, "sendStatus").any(|entry| part(entry, key).is_some());
    if any("read") || any("viewed") {
        MessageStatus::Read
    } else if any("delivered") {
        MessageStatus::Delivered
    } else if any("sent") {
        MessageStatus::Sent
    } else if any("failed") {
        MessageStatus::Failed
    } else {
        // Only shown: what is imported is never sent.
        MessageStatus::Pending
    }
}

/// The message of an entry: `None` for one that is not shown (expired, or of an unknown kind or
/// chat). Revisions give the message its identity; their content never comes back.
pub fn backup_message(input: &BackupItem<'_>) -> Result<Option<Message>> {
    let mut message = read_item(input)?;
    if let Some(message) = &mut message {
        cap_message(message);
    }
    Ok(message)
}

fn read_item(input: &BackupItem<'_>) -> Result<Option<Message>> {
    let &BackupItem {
        archive_id,
        cursor,
        item,
        directory,
        now,
    } = input;
    let Some(item) = item.as_object() else {
        return Ok(None);
    };
    let kinds = ["incoming", "outgoing", "directionless"];
    if kinds.iter().all(|kind| part(item, kind).is_none()) {
        return Ok(None);
    }
    let conversation = directory.conversation(&decimal_of(item, "chatId")?)?;
    let from = author(item, "authorId", directory)?;
    let (Some(conversation), Some(from)) = (conversation, from) else {
        return Ok(None);
    };
    let original = records(item, "revisions").next().unwrap_or(item);
    let direction = original
        .get("incoming")
        .filter(|v| !v.is_null())
        .or_else(|| original.get("outgoing"))
        .and_then(Value::as_object);
    // A time that is none is replaced by the receive time, else now.
    let received = sent_time(direction.and_then(|d| d.get("dateReceived")))?;
    let sent_at = sent_time(original.get("dateSent"))?.unwrap_or(received.unwrap_or(now));
    // A timer is at most what the protocol can carry.
    let duration = timestamp(item.get("expiresInMs"))?.min(i64::from(MAX_EXPIRE_SECONDS) * 1000);
    let start = timestamp(item.get("expireStartDate"))?;
    let expires_at = (duration > 0 && start > 0).then(|| start + duration);
    if expires_at.is_some_and(|at| !is_safe(at) || at <= now) {
        return Ok(None);
    }

    let mut message = Message::new(conversation.id, from.clone(), sent_at);
    message.received_at = received.unwrap_or(sent_at);
    message.status = status(item);
    message.phone_unread = part(item, "incoming").is_some_and(|i| !flag(i, "read"));
    message.history_cursor = Some(format!("{archive_id}:{cursor}"));
    message.expires_at = expires_at;
    message.expires_after_read_ms = (duration > 0 && start == 0).then_some(duration);
    let place = format!("history:{archive_id}:{cursor}");

    if part(item, "remoteDeletedMessage").is_some() || part(item, "adminDeletedMessage").is_some() {
        message.deleted = true;
        let admin = part_or_empty(item, "adminDeletedMessage");
        message.deleted_by = author(admin, "adminId", directory)?.cloned();
    } else if let Some(view_once) = part(item, "viewOnceMessage") {
        "View-once media — open it on your phone.".clone_into(&mut message.body);
        message.reactions = reactions(Some(view_once), directory, now)?;
    } else if let Some(standard) = part(item, "standardMessage") {
        let body = part_or_empty(standard, "text");
        text(body, "body").clone_into(&mut message.body);
        message.ranges = body_ranges(body);
        message.quote = quote(standard, directory)?;
        message.attachments = records(standard, "attachments")
            .enumerate()
            .filter_map(|(at, entry)| listed_attachment(entry, format!("{place}:attachment:{at}")))
            .take(MAX_ATTACHMENTS)
            .collect();
        message.reactions = reactions(Some(standard), directory, now)?;
        message.previews = Some(link_previews(standard, &place)).filter(|p| !p.is_empty());
        if let Some(rest) = part(standard, "longText")
            && message.attachments.len() < MAX_ATTACHMENTS
        {
            let file = long_text(rest, format!("{place}:longText:0"));
            message.attachments.push(file);
        }
        let revisions = records(item, "revisions").count();
        if revisions > 0 {
            message.edits = u32::try_from(revisions).ok();
            message.edited_at = Some(sent_time(item.get("dateSent"))?.unwrap_or(now));
        }
    } else {
        let Some(content) = additional_content(item)? else {
            return Ok(None);
        };
        let system = content.system;
        fill(&mut message, content, directory, &place, now)?;
        if system {
            message.id = MessageId::system(from, sent_at, "history-update");
        }
    }
    Ok(Some(message))
}

fn fill(
    message: &mut Message,
    content: Content<'_>,
    directory: &BackupDirectory,
    place: &str,
    now: Millis,
) -> Result<()> {
    message.body = content.body;
    message.reactions = reactions(content.reactions, directory, now)?;
    if let Some(formatted) = content.formatted {
        message.ranges = body_ranges(formatted);
    }
    message.sticker = content.sticker.map(|sticker| StickerContent {
        pack_id: sticker.pack_id,
        sticker_id: sticker.id,
        emoji: sticker.emoji,
        url: None,
        backup_attachment: sticker
            .data
            .map(|data| attachment(data, format!("{place}:sticker:0"))),
    });
    message.poll = content
        .poll
        .map(|poll| backup_poll(poll, directory))
        .transpose()?;
    if let Some(rest) = content.long_text {
        let file = long_text(rest, format!("{place}:longText:0"));
        message.attachments.push(file);
    }
    if content.system {
        message.kind = MessageKind::System;
        message.system_text = Some(message.body.clone());
    }
    Ok(())
}
