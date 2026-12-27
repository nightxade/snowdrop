//! Sends forwarded messages: each is an ordinary message of its chat, with a state and a "try
//! again" of its own there.

use std::collections::{HashMap, HashSet};

use futures_util::future::join_all;
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{OutgoingFile, OutgoingPreview};
use snowdrop_core::error::Result;
use snowdrop_core::services::send::{DraftFormat, MESSAGE_TOO_LONG, OutgoingDraft};
use snowdrop_domain::limits::{attachment_problem, attachment_problem_message};
use snowdrop_domain::message::StickerContent;
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_domain::{ConversationId, MessageId};

use super::targets::{Target, unavailable};
use crate::look::Look;

const NOT_SENT: &str = "Couldn't send.";

/// A message as it goes out.
#[derive(Clone)]
pub(super) struct Item {
    pub id: MessageId,
    pub content: Content,
}

#[derive(Clone)]
pub(super) enum Content {
    Sticker(StickerContent),
    Text {
        text: String,
        files: Vec<OutgoingFile>,
        preview: Option<OutgoingPreview>,
    },
}

/// What one chat has of it so far, for another try to add only the rest.
#[derive(Clone, Default)]
pub(super) struct Progress {
    pub delivered: HashSet<MessageId>,
    /// The message that waits in the chat as failed, and what it was sent for. Another try takes
    /// its place.
    refused: Option<(MessageId, String)>,
}

pub(super) enum End {
    Sent,
    /// Nothing was tried: nothing can be sent there now.
    Skipped(String),
    Failed(String),
}

pub(super) struct Outcome {
    pub chat: ConversationId,
    pub progress: Progress,
    pub end: End,
}

/// To all chats at once, and to each in order.
pub(super) async fn send_to_all(
    app: &Snowdrop,
    targets: &[Target],
    items: &[Item],
    progress: &HashMap<ConversationId, Progress>,
) -> Vec<Outcome> {
    join_all(targets.iter().map(|target| async {
        let mut progress = progress.get(&target.chat).cloned().unwrap_or_default();
        let end = send_to(app, target, items, &mut progress).await;
        Outcome {
            chat: target.chat.clone(),
            progress,
            end,
        }
    }))
    .await
}

async fn send_to(app: &Snowdrop, target: &Target, items: &[Item], progress: &mut Progress) -> End {
    let chat = &target.chat;
    // It may have changed since it was picked.
    let why = {
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let chat = look.conversations.get(chat);
        chat.and_then(|chat| unavailable(&look, chat))
    };
    if let Some(why) = why {
        return End::Skipped(format!("{why}."));
    }
    if !target.begun {
        let begun = target.who.as_ref().and_then(|who| app.chat_with(who));
        if begun.is_none() {
            return End::Failed("This chat isn't available.".to_owned());
        }
    }
    let is_request = app.app().request_state(chat) == MessageRequestState::Request;
    if is_request && !app.requests.accept(chat).await {
        return End::Failed("Couldn't accept the message request.".to_owned());
    }
    for item in items {
        if progress.delivered.contains(&item.id) {
            continue;
        }
        match send_item(app, chat, item, progress).await {
            Ok(None) => {}
            Ok(Some(why)) => return End::Failed(why),
            Err(error) => {
                log::warn!("a message was not forwarded: {:?}", error.kind);
                let too_long = error.detail == MESSAGE_TOO_LONG;
                let why = if too_long { MESSAGE_TOO_LONG } else { NOT_SENT };
                return End::Failed(why.to_owned());
            }
        }
    }
    End::Sent
}

/// Answers with why it did not go.
async fn send_item(
    app: &Snowdrop,
    chat: &ConversationId,
    item: &Item,
    progress: &mut Progress,
) -> Result<Option<String>> {
    // What is sent shows only where the chat's end is.
    let is_elsewhere = {
        let messages = app.stores.messages.get();
        messages
            .window(chat)
            .is_some_and(|window| !window.at_present)
    };
    if is_elsewhere {
        app.history.jump_to_present(chat).await;
    }
    if let Some((_, nonce)) = progress.refused.take_if(|(id, _)| *id == item.id) {
        app.send.discard(chat, &nonce).await?;
    }
    let nonce = match &item.content {
        Content::Sticker(sticker) => {
            let sent = app.send.send_sticker(chat.clone(), sticker.clone(), None);
            sent.await?
        }
        Content::Text {
            text,
            files,
            preview,
        } => {
            for file in files {
                let size = file.data.size().unwrap_or_default();
                if let Some(problem) = attachment_problem(size) {
                    return Ok(Some(attachment_problem_message(Some(&file.name), problem)));
                }
            }
            let draft = OutgoingDraft {
                files: files.clone(),
                // It was made from the message, whatever the user's own setting is.
                format: Some(DraftFormat::Markdown),
                preview: preview.clone(),
                ..OutgoingDraft::text(chat.clone(), text)
            };
            match app.send.send(draft).await? {
                Some(nonce) => nonce,
                None => return Ok(Some("There was nothing to send.".to_owned())),
            }
        }
    };
    if app.send.has_failed(&nonce).await? {
        progress.refused = Some((item.id.clone(), nonce));
        return Ok(Some(NOT_SENT.to_owned()));
    }
    progress.delivered.insert(item.id.clone());
    Ok(None)
}
