//! What the user does to a message: edit, react, delete, pin.

use snowdrop_domain::editing::{is_editable_content, is_within_delete_window};
use snowdrop_domain::markdown::ParsedMarkdown;
use snowdrop_domain::message::{MessageKind, Reaction, SentCustomEmoji, SystemAction};
use snowdrop_domain::text::trim;
use snowdrop_domain::timeline_lines::pinned_text;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};

use super::super::early::Watch;
use super::super::previews;
use super::super::system_line::{SystemLine, add_local_system_line};
use super::change::{Back, Change, Edited, Meanwhile, Ongoing};
use super::delivery::rewrite_input;
use super::draft::{preview_id, require_sendable_length, shown_preview};
use super::{Outgoing, OutgoingDraft, SendService, is_real};
use crate::backend::{
    Feature, FileData, MessageRef, OutgoingContent, OutgoingFile, OutgoingPreview,
};
use crate::error::Result;

/// What an edit does about the message's link preview. Whoever gets the edit has only the preview
/// that comes with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditPreview {
    /// It goes along again, as long as its link is still in the text.
    Keep,
    Drop,
    /// Just made, for a link the edit added.
    New(OutgoingPreview),
}

impl SendService {
    /// Edits a message of the user's own. `false`: it can't be, nothing changed, or it failed. An
    /// error means the text can't be saved as it is.
    pub fn edit(
        &self,
        chat: &ConversationId,
        id: &MessageId,
        text: String,
        mentions: Vec<ContactId>,
        preview: EditPreview,
    ) -> impl Future<Output = Result<bool>> + use<> {
        let (this, chat, id) = (self.clone(), chat.clone(), id.clone());
        self.run(async move { this.edit_now(&chat, &id, text, mentions, preview).await })
    }

    async fn edit_now(
        &self,
        chat: &ConversationId,
        id: &MessageId,
        text: String,
        mentions: Vec<ContactId>,
        preview: EditPreview,
    ) -> Result<bool> {
        let me = self.me()?;
        let original = self.loaded(chat, id);
        let Some(original) = original.filter(|m| m.author_id == me && !m.deleted) else {
            return Ok(false);
        };
        // Through the plugins like a new message. An edit has no files or quote of its own.
        let draft = self.0.pipeline.transform(OutgoingDraft {
            mentions,
            preview: match &preview {
                EditPreview::New(preview) => Some(preview.clone()),
                EditPreview::Keep | EditPreview::Drop => None,
            },
            ..OutgoingDraft::text(chat.clone(), text)
        });
        let preview = match (preview, draft.preview) {
            (EditPreview::New(_), Some(changed)) => EditPreview::New(changed),
            (preview, _) => preview,
        };
        if self.refusal(chat).is_some() {
            return Ok(false);
        }
        let text = self.compose(&draft.text, &draft.mentions, draft.format);
        let same = text.body == original.body && text.ranges == original.ranges;
        if trim(&text.body).is_empty() || same {
            return Ok(false);
        }
        require_sendable_length(&text.body)?;

        let kept = original.sent_emoji.as_deref().unwrap_or_default();
        if let Some(out) = self.outgoing_of(&original).filter(|o| !o.in_flight.get()) {
            self.rewrite_unsent(chat, id, &out, text, kept).await?;
            return Ok(true);
        }

        // Past this the apps of the others would not take it.
        let now = self.0.app.runtime.now();
        if !is_editable_content(&original, Some(&me), now) {
            return Ok(false);
        }
        let is_kept = preview == EditPreview::Keep;
        let preview = self.preview_for_edit(&original, &text.body, preview).await;
        let used = self.used_emoji(&text.body, kept).await?;
        let name = format!("{}-{now}", original.sent_at);
        let shown = match &preview {
            Some(_) if is_kept => original.previews.clone(),
            Some(preview) => {
                if let Some(image) = &preview.image {
                    self.0.files.put(preview_id(&name), image.clone());
                }
                Some(vec![shown_preview(preview, &name)?])
            }
            None => None,
        };
        let edited = Edited {
            body: text.body,
            ranges: text.ranges,
            at: now,
            sent_emoji: used.refs,
            images: used.images,
            shown,
            preview,
            kept: is_kept,
            before: Box::new((*original).clone()),
        };
        let done = self
            .change(chat, id, Change::Edit(Box::new(edited)))
            .await?;
        if !done {
            self.0.files.remove(&preview_id(&name));
        }
        Ok(done)
    }

    /// Changes what the next try sends.
    async fn rewrite_unsent(
        &self,
        chat: &ConversationId,
        id: &MessageId,
        out: &Outgoing,
        text: ParsedMarkdown,
        kept: &[SentCustomEmoji],
    ) -> Result<()> {
        rewrite_input(out, &text.body, &text.ranges);
        let used = self.used_emoji(&text.body, kept).await?;
        if let OutgoingContent::Text(content) = &mut out.input.borrow_mut().content
            && self.0.app.can(Feature::CustomEmojiDelivery)
        {
            content.custom_emoji = used.images;
        }
        let rewrite = move |m: &mut Message| {
            m.body.clone_from(&text.body);
            m.ranges.clone_from(&text.ranges);
            m.sent_emoji = Some(used.refs.clone());
        };
        let messages = &self.0.app.stores.messages;
        messages.update(|m| m.update(chat, id, &rewrite));
        self.change_stored(id, rewrite).await?;
        self.store_input(out).await
    }

    /// The preview an edit sends. A message with files has none.
    async fn preview_for_edit(
        &self,
        original: &Message,
        body: &str,
        preview: EditPreview,
    ) -> Option<OutgoingPreview> {
        if !original.attachments.is_empty() {
            return None;
        }
        let old = match preview {
            EditPreview::Drop => return None,
            EditPreview::New(preview) => return Some(preview).filter(|p| body.contains(&p.url)),
            EditPreview::Keep => original.previews.as_ref()?.first()?,
        };
        if !body.contains(&old.url) {
            return None;
        }
        let mut image = None;
        // Without its picture the card still goes.
        if let Some(shown) = &old.image
            && self.0.app.can(Feature::Attachments)
        {
            let chat = &original.conversation_id;
            match self.0.app.backend.attachment(chat, shown, false).await {
                Ok(media) => {
                    image = Some(OutgoingFile {
                        name: String::new(),
                        content_type: shown.content_type.clone(),
                        data: FileData::Memory(media.bytes),
                        size: shown.width.zip(shown.height),
                        voice_note: false,
                    });
                }
                Err(error) => log::debug!("an edit goes without its preview's picture: {error}"),
            }
        }
        Some(OutgoingPreview {
            url: old.url.clone(),
            title: old.title.clone().unwrap_or_else(|| old.url.clone()),
            description: old.description.clone(),
            image,
        })
    }

    /// Adds or replaces the user's reaction, or takes it back.
    pub fn react(
        &self,
        target: &Message,
        emoji: &str,
        remove: bool,
    ) -> impl Future<Output = Result<bool>> + use<> {
        let (this, target, emoji) = (self.clone(), target.clone(), emoji.to_owned());
        self.run(async move {
            let me = this.me()?;
            let chat = &target.conversation_id;
            if this.refusal(chat).is_some() {
                return Ok(false);
            }
            let change = Change::React {
                previous: target.reactions.iter().find(|r| r.author_id == me).cloned(),
                reaction: Reaction {
                    emoji,
                    author_id: me,
                    at: this.0.app.runtime.now(),
                },
                remove,
            };
            this.change(chat, &target.id, change).await
        })
    }

    /// A click on a reaction: takes the user's back if it is that one, else makes it that one.
    pub fn toggle_reaction(
        &self,
        target: &Message,
        emoji: &str,
    ) -> impl Future<Output = Result<bool>> + use<> {
        let me = self.0.app.self_id();
        let ours = |r: &Reaction| Some(&r.author_id) == me.as_ref() && r.emoji == emoji;
        self.react(target, emoji, target.reactions.iter().any(ours))
    }

    pub fn delete_for_everyone(
        &self,
        target: &Message,
    ) -> impl Future<Output = Result<bool>> + use<> {
        let (this, target) = (self.clone(), target.clone());
        self.run(async move {
            let me = this.me()?;
            let chat = &target.conversation_id;
            if target.author_id != me || target.deleted {
                return Ok(false);
            }
            if let Some(out) = this.outgoing_of(&target).filter(|o| !o.in_flight.get()) {
                // Nobody has it.
                this.discard_now(chat, &out.nonce).await?;
                return Ok(true);
            }
            // The others would drop a later one without a word.
            let now = this.0.app.runtime.now();
            if !is_within_delete_window(&target, now, Some(&me)) || this.refusal(chat).is_some() {
                return Ok(false);
            }
            let change = Change::Delete {
                admin: None,
                before: Box::new(target.clone()),
            };
            this.change(chat, &target.id, change).await
        })
    }

    /// An admin of the group deletes someone's message for everyone.
    pub fn admin_delete(&self, target: &Message) -> impl Future<Output = Result<bool>> + use<> {
        let (this, target) = (self.clone(), target.clone());
        self.run(async move {
            let app = &this.0.app;
            let (chat, id) = (&target.conversation_id, &target.id);
            if !app.can(Feature::AdminDelete) || target.deleted || id.is_pending() {
                return Ok(false);
            }
            let me = this.me()?;
            let now = app.runtime.now();
            if this.refusal(chat).is_some() || !is_within_delete_window(&target, now, Some(&me)) {
                return Ok(false);
            }
            let change = Change::Delete {
                admin: Some(me),
                before: Box::new(target.clone()),
            };
            let done = this.change_sent(chat, id, change).await?;
            if done {
                // Nothing shows its files any more.
                this.0.sync.parts().cleanup.release([&target]);
            }
            Ok(done)
        })
    }

    pub fn pin(&self, target: &Message, pin: bool) -> impl Future<Output = Result<bool>> + use<> {
        let (this, target) = (self.clone(), target.clone());
        self.run(async move {
            let app = &this.0.app;
            let chat = &target.conversation_id;
            let possible = app.can(Feature::Pins)
                && !target.deleted
                && target.kind == MessageKind::Normal
                && this.refusal(chat).is_none();
            if !possible {
                return Ok(false);
            }
            let was = target.pinned == Some(true);
            let done = this
                .change(chat, &target.id, Change::Pin { pin, was })
                .await?;
            if done && pin && !target.id.is_pending() {
                let mut line = SystemLine::new(chat.clone(), this.me()?, pinned_text("You"), "pin");
                line.action = Some(SystemAction::GoToMessage {
                    message_id: target.id.clone(),
                });
                if let Err(error) = add_local_system_line(app, line).await {
                    log::error!("noting a pin failed: {error}");
                }
            }
            Ok(done)
        })
    }

    /// Deletes a message here and on the user's other devices, and tells nobody else. One that was
    /// never sent is discarded.
    pub fn delete_for_me(&self, target: &Message) -> impl Future<Output = Result<()>> + use<> {
        let (this, target) = (self.clone(), target.clone());
        self.run(async move {
            if let Some(out) = this.outgoing_of(&target) {
                return this.discard_now(&target.conversation_id, &out.nonce).await;
            }
            let app = &this.0.app;
            let id = target.id.clone();
            // First, so that nothing else has changed if it can't be done.
            app.archive.run(move |h| h.delete(&id)).await?;
            let parts = this.0.sync.parts();
            this.0.sync.expiry().remember(target.id.clone());
            parts.deleted.add_messages(std::slice::from_ref(&target.id));
            parts.cleanup.release([&target]);
            let shown = previews::take_out(app, std::slice::from_ref(&target)).await;
            this.sync_delete(&target);
            shown
        })
    }

    /// Never brings the message back or bothers the user.
    fn sync_delete(&self, target: &Message) {
        let app = &self.0.app;
        if !app.can(Feature::DeleteSync) || !is_real(target) {
            return;
        }
        let (app, target) = (std::rc::Rc::clone(app), target.clone());
        let tell = async move {
            let (chat, gone) = (&target.conversation_id, [MessageRef::to(&target)]);
            let told = app.backend.sync_delete_for_me(chat, &gone);
            if let Err(error) = told.await {
                log::warn!("delete sync failed: {error}");
            }
        };
        self.0.app.runtime.spawn(tell).detach();
    }

    // How a change is made

    /// Makes a change to a message, sent or on its way. On one that is on its way it shows now and
    /// is told to the backend after it.
    async fn change(&self, chat: &ConversationId, id: &MessageId, change: Change) -> Result<bool> {
        if !id.is_pending() {
            return self.change_sent(chat, id, change).await;
        }
        let nonce = id.as_str().trim_start_matches("pending:");
        let Some(out) = self.outgoing(nonce) else {
            return Ok(false);
        };
        let before = self.loaded(chat, id);
        let op = Ongoing::new(&self.0.sequences, id, before.as_deref(), change);
        self.change_shown(chat, id, |m| op.change.apply(m));
        out.queue.borrow_mut().push(op);
        Ok(true)
    }

    /// Shows a change, tells the backend, then stores it, or takes it back if that failed. It is
    /// made to the message as it is each time, so nothing that happens meanwhile is lost.
    pub(super) async fn change_sent(
        &self,
        chat: &ConversationId,
        id: &MessageId,
        change: Change,
    ) -> Result<bool> {
        let app = &self.0.app;
        let target = if let Some(loaded) = self.loaded(chat, id) {
            Some((*loaded).clone())
        } else {
            let id = id.clone();
            app.archive.run(move |h| h.get(&id)).await?
        };
        let Some(target) = target else {
            return Ok(false);
        };
        let mut op = Ongoing::new(&self.0.sequences, id, Some(&target), change);
        self.change_shown(chat, id, |m| op.change.apply(m));
        let restores = matches!(op.change, Change::Delete { .. });
        let watch = restores.then(|| self.0.sync.parts().early.taken_back.watch(id));
        let told = if matches!(op.change, Change::React { .. }) {
            let call = op.change.send(app, &target);
            self.0.reactions.in_order(id, call).await
        } else {
            op.change.send(app, &target).await
        };
        if let Err(error) = told {
            self.take_back(chat, id, &mut op, watch.as_ref());
            log::error!("{} failed: {error}", op.change.name());
            return Ok(false);
        }
        op.succeeded();
        drop(watch);
        self.change_stored(id, move |m| op.change.apply(m)).await?;
        Ok(true)
    }

    /// Undoes a change that failed, unless a newer one is what shows.
    pub(super) fn take_back(
        &self,
        chat: &ConversationId,
        id: &MessageId,
        op: &mut Ongoing,
        watch: Option<&Watch>,
    ) {
        let Some(back) = op.failed() else { return };
        let newest_vote = self.0.votes.borrow().get(id).map_or(0, |v| v.shown);
        let meanwhile = Meanwhile {
            confirmed: match &back {
                Back::To(message) => Some(message),
                Back::Before => None,
            },
            taken_back: watch,
            newest_vote,
        };
        self.change_shown(chat, id, |m| op.change.undo(m, &meanwhile));
    }
}
