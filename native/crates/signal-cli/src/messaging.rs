//! What the user sends: messages, edits, reactions and the rest.

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::future::join_all;
use futures_util::{StreamExt, TryStreamExt, stream};
use indexmap::IndexMap;
use serde_json::{Value, json};
use snowdrop_core::Result;
use snowdrop_core::backend::{
    EditInput, EditResult, Feature, FileData, Media, MessageRef, OutgoingContent, OutgoingEmoji,
    OutgoingFile, OutgoingPreview, OutgoingText, PartialFailure, PinInput, PollVoteInput,
    ReactInput, ReadSummary, ReceiptOutcome, SendInput, SendResult, SyncOutcome,
};
use snowdrop_core::error::{ErrorKind, Outcome};
use snowdrop_domain::ConversationId;
use snowdrop_domain::ConversationKind;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Attachment, LinkPreview, Quote};

use crate::errors::failure;
use crate::media::{
    STAGE_FROM_BYTES, check_inline, check_outgoing, encode_preview, outgoing_record,
    safe_media_type,
};
use crate::params::{
    CustomEmoji, MessageInput, Params, PreviewParam, data_uri, message_params, pin_duration,
    poll_create_params, poll_vote_params, recipient_failures, sticker_param,
    summarise_read_replies,
};
use crate::rpc::{Call, call_detailed, invalid_response, send_error};
use crate::session::Session;
use crate::transport::Transport;
use crate::wire;

/// Quotes of what we sent, kept so that an edit can repeat them.
const SENT_QUOTES_MAX: usize = 500;
const ENCODE_AT_ONCE: usize = 2;

#[derive(Default)]
pub(crate) struct Memory {
    sent_quotes: RefCell<IndexMap<(ConversationId, Millis), Quote>>,
}

impl Memory {
    fn remember(&self, chat: &ConversationId, sent_at: Millis, quote: Quote) {
        let mut quotes = self.sent_quotes.borrow_mut();
        quotes.insert((chat.clone(), sent_at), quote);
        while quotes.len() > SENT_QUOTES_MAX {
            quotes.shift_remove_index(0);
        }
    }

    fn quote(&self, chat: &ConversationId, sent_at: Millis) -> Option<Quote> {
        self.sent_quotes
            .borrow()
            .get(&(chat.clone(), sent_at))
            .cloned()
    }
}

/// Files staged for one send, removed however it ends.
struct Staged {
    transport: Rc<dyn Transport>,
    paths: RefCell<Vec<String>>,
}

impl Drop for Staged {
    fn drop(&mut self) {
        for path in self.paths.get_mut() {
            self.transport.unstage(path);
        }
    }
}

fn base36(mut number: u64) -> String {
    let mut digits = Vec::new();
    loop {
        let digit = u32::try_from(number % 36).unwrap_or(0);
        digits.extend(char::from_digit(digit, 36));
        number /= 36;
        if number == 0 {
            break;
        }
    }
    digits.into_iter().rev().collect()
}

/// A time as the replies give it.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a time in milliseconds; saturating is what is wanted"
)]
pub(crate) fn millis(time: f64) -> Millis {
    time as Millis
}

fn with(mut params: Params, extra: Value) -> Params {
    if let Value::Object(extra) = extra {
        params.extend(extra);
    }
    params
}

impl Session {
    /// A call whose error says who it missed, where that matters.
    async fn command(&self, what: Call<'_>) -> Result<Value> {
        let account = self.account.as_deref();
        call_detailed(&self.env.runtime, &*self.env.transport, account, what)
            .await
            .map_err(send_error)
    }

    async fn send_call(&self, what: Call<'_>) -> Result<wire::SendReply> {
        let (method, mutating) = (what.method, what.mutating);
        let reply = self.command(what).await?;
        wire::send_result(&reply).ok_or_else(|| invalid_response(method, mutating))
    }

    async fn bytes(&self, data: &FileData) -> Result<std::sync::Arc<[u8]>> {
        Ok(match data {
            FileData::Memory(bytes) => std::sync::Arc::clone(bytes),
            FileData::Disk(path) => self.env.transport.read(path).await?.into(),
        })
    }

    /// What `send` gets for one file, and our own record of it.
    async fn encode_file(
        &self,
        file: &OutgoingFile,
        id: String,
        staged: &Staged,
    ) -> Result<(String, Attachment)> {
        let bytes = self.bytes(&file.data).await?;
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        check_outgoing(&file.name, size)?;
        let mut param = None;
        if size > STAGE_FROM_BYTES {
            match self.env.transport.stage(&bytes, &file.name).await {
                Ok(path) => {
                    staged.paths.borrow_mut().push(path.clone());
                    param = Some(path);
                }
                // It goes inline instead, if it is small enough for that.
                Err(error) => log::warn!("a big file could not be staged: {error}"),
            }
        }
        let param = if let Some(path) = param {
            path
        } else {
            let long = self.env.features.get().has(Feature::LargeRequests);
            check_inline(&file.name, size, long)?;
            data_uri(&file.content_type, &file.name, &bytes)?
        };
        let mut record = outgoing_record(file, id, size);
        (record.width, record.height) = file.size.map_or((None, None), |(w, h)| (Some(w), Some(h)));
        let shown = safe_media_type(&file.content_type);
        if shown.starts_with("image/")
            && let Some(thumbnail) = &self.env.options.thumbnailer
        {
            let media = Media {
                content_type: shown.to_owned(),
                bytes,
            };
            if let Some(small) = thumbnail(media).await {
                // A GIF's preview would be one still frame: it is shown from the kept original.
                if shown != "image/gif" {
                    record.url = Some(small.url);
                }
                record.width = Some(small.width);
                record.height = Some(small.height);
            }
        }
        Ok((param, record))
    }

    async fn encode_files(
        &self,
        files: &[OutgoingFile],
        stamp: &str,
        staged: &Staged,
    ) -> Result<(Vec<String>, Vec<Attachment>)> {
        let encoded: Vec<(String, Attachment)> = stream::iter(files.iter().enumerate())
            .map(|(at, file)| self.encode_file(file, format!("local:{stamp}:{at}"), staged))
            .buffered(ENCODE_AT_ONCE)
            .try_collect()
            .await?;
        Ok(encoded.into_iter().unzip())
    }

    async fn encode_link(
        &self,
        preview: Option<&OutgoingPreview>,
        id: String,
    ) -> Result<Option<(PreviewParam, LinkPreview)>> {
        let Some(preview) = preview else {
            return Ok(None);
        };
        let image = match &preview.image {
            Some(file) => Some(self.bytes(&file.data).await?),
            None => None,
        };
        encode_preview(preview, image.as_deref(), id).map(Some)
    }

    fn encode_emoji(&self, emoji: &[OutgoingEmoji]) -> Result<Vec<CustomEmoji>> {
        // Never to a daemon that has not said it delivers them.
        if !self.env.features.get().has(Feature::CustomEmojiDelivery) {
            return Ok(Vec::new());
        }
        emoji
            .iter()
            .map(|e| {
                Ok(CustomEmoji {
                    name: e.name.clone(),
                    attachment: data_uri(&e.image.content_type, &e.name, &e.image.bytes)?,
                })
            })
            .collect()
    }

    pub async fn send(self: &Rc<Self>, message: SendInput) -> Result<SendResult> {
        let SendInput {
            chat,
            content,
            quote,
        } = message;
        let target = self.target(&chat)?;
        let staged = Staged {
            transport: Rc::clone(&self.env.transport),
            paths: RefCell::default(),
        };
        let stamp = base36(u64::try_from(self.now()).unwrap_or(0));
        let (method, params, timeout, attachments, preview) = match &content {
            OutgoingContent::Poll(poll) => {
                let params = with(target, Value::Object(poll_create_params(poll)?));
                ("sendPollCreate", params, 60, None, None)
            }
            OutgoingContent::Sticker(sticker) => {
                let sticker = sticker_param(&sticker.pack_id, sticker.sticker_id)
                    .map_err(|_| failure(ErrorKind::User, "This sticker can't be sent."))?;
                let params = message_params(&MessageInput {
                    body: "",
                    ranges: &[],
                    quote: quote.as_ref(),
                    attachments: &[],
                    voice_note: false,
                    edit_timestamp: None,
                    custom_emoji: &[],
                    preview: None,
                    sticker: Some(&sticker),
                });
                let params = with(target, Value::Object(params));
                ("send", params, 60, None, None)
            }
            OutgoingContent::Text(text) => {
                let OutgoingText {
                    body,
                    ranges,
                    files,
                    custom_emoji,
                    preview,
                } = text;
                let (paths, records) = self.encode_files(files, &stamp, &staged).await?;
                let link = self
                    .encode_link(preview.as_ref(), format!("local:{stamp}:preview"))
                    .await?;
                let emoji = self.encode_emoji(custom_emoji)?;
                let params = message_params(&MessageInput {
                    body,
                    ranges,
                    quote: quote.as_ref(),
                    attachments: &paths,
                    voice_note: files.iter().any(|f| f.voice_note),
                    edit_timestamp: None,
                    custom_emoji: &emoji,
                    preview: link.as_ref().map(|l| &l.0),
                    sticker: None,
                });
                let params = with(target, Value::Object(params));
                let timeout = if paths.is_empty() { 60 } else { 180 };
                let records = (!records.is_empty()).then_some(records);
                ("send", params, timeout, records, link.map(|l| l.1))
            }
        };
        let call = Call::new(method, params).within(timeout).mutating();
        let reply = self.send_call(call).await?;
        let at = millis(reply.timestamp);
        if let Some(quote) = quote
            && method == "send"
        {
            self.messaging.remember(&chat, at, quote);
        }
        self.note_peer(&chat, at);
        Ok(SendResult {
            sent_at: at,
            attachments,
            preview,
            failures: recipient_failures(&reply),
        })
    }

    pub async fn edit(&self, edit: EditInput) -> Result<EditResult> {
        let target = self.target(&edit.chat)?;
        // An edit replaces the whole message, so what was quoted is repeated.
        let quote = edit
            .quote
            .or_else(|| self.messaging.quote(&edit.chat, edit.target_sent_at));
        let id = format!("local:{}:preview", edit.target_sent_at);
        let link = self.encode_link(edit.preview.as_ref(), id).await?;
        let emoji = self.encode_emoji(&edit.custom_emoji)?;
        let params = message_params(&MessageInput {
            body: &edit.body,
            ranges: &edit.ranges,
            quote: quote.as_ref(),
            attachments: &[],
            voice_note: false,
            edit_timestamp: Some(edit.target_sent_at),
            custom_emoji: &emoji,
            preview: link.as_ref().map(|l| &l.0),
            sticker: None,
        });
        let params = with(target, Value::Object(params));
        let reply = self.send_call(Call::new("send", params).within(60)).await?;
        Ok(EditResult {
            sent_at: millis(reply.timestamp),
            preview: link.map(|l| l.1),
        })
    }

    /// A call about a chat: its target and what `extra` says.
    async fn to_chat(&self, method: &str, chat: &ConversationId, extra: Value) -> Result<()> {
        let params = with(self.target(chat)?, extra);
        self.command(Call::new(method, params)).await?;
        Ok(())
    }

    fn about(message: &MessageRef) -> Value {
        json!({ "targetAuthor": message.author, "targetTimestamp": message.sent_at })
    }

    pub async fn react(&self, reaction: ReactInput) -> Result<()> {
        let mut extra = Self::about(&reaction.target);
        extra["emoji"] = reaction.emoji.into();
        extra["remove"] = reaction.remove.into();
        self.to_chat("sendReaction", &reaction.chat, extra).await
    }

    pub async fn delete_for_everyone(&self, chat: &ConversationId, sent_at: Millis) -> Result<()> {
        let extra = json!({ "targetTimestamp": sent_at });
        self.to_chat("remoteDelete", chat, extra).await
    }

    pub async fn admin_delete(&self, chat: &ConversationId, message: &MessageRef) -> Result<()> {
        if !matches!(chat.parts(), Some((ConversationKind::Group, _))) {
            return Err(failure(
                ErrorKind::User,
                "Admin delete is only possible in groups",
            ));
        }
        self.to_chat("sendAdminDelete", chat, Self::about(message))
            .await
    }

    pub async fn pin(&self, pin: PinInput) -> Result<()> {
        let mut extra = Self::about(&pin.target);
        if pin.pin {
            extra["pinDuration"] = pin_duration(pin.seconds).into();
            self.to_chat("sendPinMessage", &pin.chat, extra).await
        } else {
            self.to_chat("sendUnpinMessage", &pin.chat, extra).await
        }
    }

    pub async fn vote_poll(&self, vote: PollVoteInput) -> Result<()> {
        let extra = Value::Object(poll_vote_params(&vote)?);
        self.to_chat("sendPollVote", &vote.chat, extra).await
    }

    pub async fn end_poll(&self, chat: &ConversationId, sent_at: Millis) -> Result<()> {
        let extra = json!({ "pollTimestamp": sent_at });
        self.to_chat("sendPollTerminate", chat, extra).await
    }

    pub async fn set_typing(&self, chat: &ConversationId, typing: bool) -> Result<()> {
        if self.target(chat)?.contains_key("noteToSelf") {
            return Ok(());
        }
        self.to_chat("sendTyping", chat, json!({ "stop": !typing }))
            .await
    }

    pub async fn mark_read(&self, messages: &[MessageRef], sync_only: bool) -> Result<ReadSummary> {
        if sync_only && !self.env.features.get().has(Feature::ReadSync) {
            return Ok(summarise_read_replies(&[]));
        }
        // By author: a receipt goes to one person.
        let mut by_author: IndexMap<String, Vec<Millis>> = IndexMap::new();
        for message in messages {
            let author = message.author.as_str();
            let own = self.is_self(author);
            if own && !sync_only {
                continue;
            }
            let author = if own {
                self.self_id()
            } else {
                author.to_owned()
            };
            by_author.entry(author).or_default().push(message.sent_at);
        }
        let of = by_author.len();
        let calls = by_author.into_iter().map(|(author, sent)| {
            let mut extra = json!({
                "recipient": author,
                "targetTimestamp": sent,
                "type": "read",
            });
            if sync_only {
                extra["syncOnly"] = true.into();
            }
            let params = with(Params::new(), extra);
            async move {
                let reply = self.call(Call::new("sendReceipt", params)).await?;
                wire::receipt_reply(&reply)
                    .map(|_| reply)
                    .ok_or_else(|| invalid_response("sendReceipt", false))
            }
        });
        let mut replies = Vec::new();
        let mut errors = Vec::new();
        for result in join_all(calls).await {
            match result {
                Ok(reply) => replies.push(reply),
                Err(error) => errors.push(error),
            }
        }
        let failed = errors.len();
        let Some(first) = errors.into_iter().next() else {
            return Ok(summarise_read_replies(&replies));
        };
        if replies.is_empty() {
            return Err(first);
        }
        let mut summary = summarise_read_replies(&replies);
        // Some went through: what the rest would have said is not known.
        if !matches!(summary.receipt, ReceiptOutcome::Failed(_)) {
            summary.receipt = ReceiptOutcome::Failed("unknown".to_owned());
        }
        if !matches!(summary.sync, SyncOutcome::Failed(_)) {
            summary.sync = SyncOutcome::Failed("unknown".to_owned());
        }
        summary.failure = Some(PartialFailure { first, failed, of });
        Ok(summary)
    }

    pub async fn sync_delete_for_me(
        &self,
        chat: &ConversationId,
        messages: &[MessageRef],
    ) -> Result<()> {
        if !self.env.features.get().has(Feature::DeleteSync) || messages.is_empty() {
            return Ok(());
        }
        let Some((kind, target)) = chat.parts() else {
            return Err(failure(ErrorKind::User, "Not a conversation id"));
        };
        let mut params = Params::new();
        if kind == ConversationKind::Group {
            params.insert("groupId".to_owned(), target.into());
        } else {
            // A number that now belongs to someone else is never addressed.
            let address = if self.identity.borrow().aliases().any(|a| a == target) {
                Some(self.self_id())
            } else {
                self.peers.borrow().address_for(target).map(str::to_owned)
            };
            let address = address.ok_or_else(|| {
                failure(ErrorKind::User, "This chat can no longer be addressed.")
                    .outcome(Outcome::NotSent)
            })?;
            params.insert("recipient".to_owned(), address.into());
        }
        let messages: Vec<Value> = messages
            .iter()
            .map(|m| {
                let author = if self.is_self(m.author.as_str()) {
                    self.self_id()
                } else {
                    m.author.to_string()
                };
                json!({ "author": author, "targetTimestamp": m.sent_at })
            })
            .collect();
        params.insert("messages".to_owned(), messages.into());
        self.call(Call::new("sendDeleteForMeSync", params)).await?;
        Ok(())
    }
}
