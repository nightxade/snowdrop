//! The messages that waited to be sent.

use std::collections::HashMap;

use serde::Deserialize;
use snowdrop_core::backend::{
    FileData, OutgoingContent, OutgoingEmoji, OutgoingFile, OutgoingPoll, OutgoingPreview,
    OutgoingText, SendInput,
};
use snowdrop_core::data_url;
use snowdrop_core::services::send::outbox;
use snowdrop_domain::ConversationId;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{BodyRange, Quote, StickerContent};
use snowdrop_history::OutboxEntry;
use zeroize::Zeroizing;

use crate::value::Value;

/// `SendInput` of the web app, as it stored it: the bytes of the files are elsewhere.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    conversation_id: ConversationId,
    #[serde(default)]
    body: String,
    #[serde(default)]
    ranges: Vec<BodyRange>,
    quote: Option<Quote>,
    #[serde(default)]
    attachments: Vec<File>,
    #[serde(default)]
    custom_emoji: Vec<Emoji>,
    preview: Option<Preview>,
    sticker: Option<StickerContent>,
    poll: Option<Poll>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    #[serde(rename = "fileName")]
    name: String,
    content_type: String,
    #[serde(default)]
    voice_note: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Emoji {
    name: String,
    data_url: String,
}

/// Its picture was not stored.
#[derive(Deserialize)]
struct Preview {
    url: String,
    title: String,
    description: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Poll {
    question: String,
    options: Vec<String>,
    allow_multiple: bool,
}

#[derive(Deserialize)]
struct Stored {
    input: Input,
}

/// The opened files, under `{nonce}:{index}`.
type Files = HashMap<String, Zeroizing<Vec<u8>>>;

/// `None` if any of its files is lost.
fn files(nonce: &str, listed: Vec<File>, opened: &mut Files) -> Option<Vec<OutgoingFile>> {
    let listed = listed.into_iter().enumerate();
    let files = listed.map(|(at, file)| {
        let data = opened.remove(&format!("{nonce}:{at}"))?;
        Some(OutgoingFile {
            name: file.name,
            content_type: file.content_type,
            data: FileData::Memory(data.as_slice().into()),
            size: None,
            voice_note: file.voice_note,
        })
    });
    files.collect()
}

/// What it was in `input`, which is what the row held. One whose file is lost comes back as
/// that: it can't be sent any more, and says so.
pub fn entry(row: &Value, input: &[u8], opened: &mut Files) -> Option<OutboxEntry> {
    let nonce = row.text("nonce")?.to_owned();
    #[allow(clippy::cast_possible_truncation, reason = "a time is a whole number")]
    let created_at = row.number("createdAt")? as Millis;
    let Stored { input } = serde_json::from_slice(input).ok()?;
    let chat = input.conversation_id;
    let lost = |nonce, chat| OutboxEntry {
        nonce,
        chat,
        created_at,
        payload: Vec::new(),
    };
    let Some(files) = files(&nonce, input.attachments, opened) else {
        return Some(lost(nonce, chat));
    };
    let content = if let Some(sticker) = input.sticker {
        OutgoingContent::Sticker(sticker)
    } else if let Some(poll) = input.poll {
        OutgoingContent::Poll(OutgoingPoll {
            question: poll.question,
            options: poll.options,
            allow_multiple: poll.allow_multiple,
        })
    } else {
        let emoji = input.custom_emoji.into_iter().filter_map(|emoji| {
            Some(OutgoingEmoji {
                name: emoji.name,
                image: data_url::decode(&emoji.data_url)?,
            })
        });
        OutgoingContent::Text(OutgoingText {
            body: input.body,
            ranges: input.ranges,
            files,
            custom_emoji: emoji.collect(),
            preview: input.preview.map(|preview| OutgoingPreview {
                url: preview.url,
                title: preview.title,
                description: preview.description,
                image: None,
            }),
        })
    };
    let send = SendInput {
        chat: chat.clone(),
        content,
        quote: input.quote,
    };
    match outbox::entry(nonce.clone(), created_at, &send) {
        Ok(entry) => Some(entry),
        Err(error) => {
            log::warn!("a message that waited could not be taken over: {error}");
            Some(lost(nonce, chat))
        }
    }
}
