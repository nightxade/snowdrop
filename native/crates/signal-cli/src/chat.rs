//! The [`ChatBackend`] of signal-cli: only hands each call to the part that does it.

use std::rc::Rc;

use async_trait::async_trait;
use serde_json::json;
use snowdrop_core::backend::{
    ArchiveRef, ArchiveState, ChatBackend, EditInput, EditResult, Event, Features, GroupChange,
    HistoryPage, HistoryQuery, Linked, Lookup, Media, MessageRef, NewGroup, PhonePrivacy,
    PhonePrivacyChange, PinInput, PollVoteInput, ProfileUpdate, ReactInput, ReadSummary,
    RequestAnswer, SafetyNumber, SendInput, SendResult, StickerPack,
};
use snowdrop_core::error::ErrorKind;
use snowdrop_core::{Result, Subscription};
use snowdrop_domain::avatar::AvatarRef;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{ConnectionStatus, Conversation};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Attachment, Message, StickerContent};
use snowdrop_domain::recipient::RecipientQuery;
use snowdrop_domain::{ContactId, ConversationId};

use crate::backend::SignalCliBackend;
use crate::errors::failure;
use crate::identity::is_uuid;
use crate::params::Params;
use crate::rpc::{Call, invalid_response};
use crate::transport::Relink;
use crate::wire;

/// The phone has this long to scan the code.
const LINK_TIMEOUT_SECS: u64 = 15 * 60;

const HISTORY_WARNING: &str = "Your device is linked, but message history could not be imported. \
     You can use Snowdrop now. Retrying history transfer requires unlinking this device on your \
     phone and linking it again.";

struct Done {
    account: String,
    number: Option<String>,
    history_warning: Option<String>,
}

impl SignalCliBackend {
    async fn finish(&self, uri: &str, device_name: &str) -> Result<Done> {
        let mut params = Params::new();
        params.insert("deviceLinkUri".to_owned(), json!(uri));
        params.insert("deviceName".to_owned(), json!(device_name));
        // Linking may complete on the daemon even if we stop waiting.
        let call = Call::new("finishLink", params)
            .within(LINK_TIMEOUT_SECS)
            .mutating();
        let reply = self.0.env.call(call).await?;
        let linked =
            wire::finish_link(&reply).ok_or_else(|| invalid_response("finishLink", true))?;
        let number = linked.number.filter(|n| !n.is_empty());
        let account = linked
            .aci
            .filter(|a| !a.is_empty())
            .or_else(|| number.clone());
        let Some(account) = account else {
            return Err(failure(
                ErrorKind::InvalidResponse,
                "finishLink returned no account",
            ));
        };
        let failed = linked.history_transfer.as_deref() == Some("FAILED");
        Ok(Done {
            account,
            number,
            history_warning: failed.then(|| HISTORY_WARNING.to_owned()),
        })
    }

    fn relink(&self) -> Result<&dyn Relink> {
        self.0.env.transport.relink().ok_or_else(|| {
            failure(
                ErrorKind::User,
                "Snowdrop can't link this signal-cli again.",
            )
        })
    }
}

fn linked(done: Done) -> Linked {
    Linked {
        account: ContactId::from(done.account),
        history_warning: done.history_warning,
    }
}

#[async_trait(?Send)]
impl ChatBackend for SignalCliBackend {
    fn kind(&self) -> &'static str {
        "signal-cli"
    }

    fn features(&self) -> Features {
        self.0.env.features.get()
    }

    fn subscribe(&self, listener: Rc<dyn Fn(&Event)>) -> Subscription {
        self.0.env.events.subscribe(move |event| listener(event))
    }

    async fn connect(&self) -> Result<()> {
        self.connect_shared().await
    }

    async fn disconnect(&self) -> Result<()> {
        self.disconnect_now().await;
        Ok(())
    }

    fn status(&self) -> ConnectionStatus {
        self.0.env.status.get()
    }

    async fn me(&self) -> Result<Contact> {
        Ok(self.session()?.me().await)
    }

    async fn contacts(&self) -> Result<Vec<Contact>> {
        Ok(self.session()?.contacts().await)
    }

    async fn conversations(&self) -> Result<Vec<Conversation>> {
        self.session()?.conversations().await
    }

    async fn send(&self, message: SendInput) -> Result<SendResult> {
        self.session()?.send(message).await
    }

    async fn edit(&self, edit: EditInput) -> Result<EditResult> {
        self.session()?.edit(edit).await
    }

    async fn react(&self, reaction: ReactInput) -> Result<()> {
        self.session()?.react(reaction).await
    }

    async fn delete_for_everyone(&self, chat: &ConversationId, sent_at: Millis) -> Result<()> {
        self.session()?.delete_for_everyone(chat, sent_at).await
    }

    async fn set_typing(&self, chat: &ConversationId, typing: bool) -> Result<()> {
        self.session()?.set_typing(chat, typing).await
    }

    async fn mark_read(
        &self,
        _chat: &ConversationId,
        messages: &[MessageRef],
        sync_only: bool,
    ) -> Result<Option<ReadSummary>> {
        self.session()?
            .mark_read(messages, sync_only)
            .await
            .map(Some)
    }

    fn has_pending_events(&self) -> bool {
        self.session().is_ok_and(|s| s.batches.get() > 0)
    }

    fn acknowledge(&self, cursor: &str) {
        let Ok(session) = self.session() else { return };
        if session.self_id().is_empty() {
            return;
        }
        let env = &session.env;
        env.options.values.set(&session.cursor_key(), cursor);
        env.transport.acknowledge(cursor);
    }

    async fn admin_delete(&self, chat: &ConversationId, message: &MessageRef) -> Result<()> {
        self.session()?.admin_delete(chat, message).await
    }

    async fn pin(&self, pin: PinInput) -> Result<()> {
        self.session()?.pin(pin).await
    }

    async fn vote_poll(&self, vote: PollVoteInput) -> Result<()> {
        self.session()?.vote_poll(vote).await
    }

    async fn end_poll(&self, chat: &ConversationId, sent_at: Millis) -> Result<()> {
        self.session()?.end_poll(chat, sent_at).await
    }

    async fn set_expire_timer(&self, chat: &ConversationId, seconds: u32) -> Result<()> {
        self.session()?.set_expire_timer(chat, seconds).await
    }

    async fn update_group(&self, chat: &ConversationId, change: GroupChange) -> Result<()> {
        self.session()?.update_group(chat, change).await
    }

    async fn create_group(&self, group: NewGroup) -> Result<Conversation> {
        self.session()?.create_group(group).await
    }

    async fn leave_group(&self, chat: &ConversationId, new_admins: &[ContactId]) -> Result<()> {
        self.session()?.leave_group(chat, new_admins).await
    }

    async fn look_up(&self, query: RecipientQuery) -> Result<Lookup> {
        self.session()?.look_up(query).await
    }

    async fn answer_request(&self, chat: &ConversationId, answer: RequestAnswer) -> Result<()> {
        self.session()?.answer_request(chat, answer).await
    }

    async fn set_blocked(&self, chat: &ConversationId, blocked: bool) -> Result<()> {
        self.session()?.set_blocked(chat, blocked).await
    }

    async fn safety_number(&self, contact: &ContactId) -> Result<Option<SafetyNumber>> {
        self.session()?.safety_number(contact).await
    }

    async fn verify_identity(&self, contact: &ContactId, digits: &str) -> Result<()> {
        self.session()?.verify_identity(contact, digits).await
    }

    async fn approve_identity(&self, contact: &ContactId) -> Result<()> {
        self.session()?.approve_identity(contact).await
    }

    async fn sync_contacts(&self) -> Result<()> {
        self.session()?.sync_contacts().await
    }

    async fn phone_privacy(&self) -> Result<PhonePrivacy> {
        self.session()?.phone_privacy().await
    }

    async fn update_phone_privacy(&self, change: PhonePrivacyChange) -> Result<()> {
        self.session()?.update_phone_privacy(change).await
    }

    async fn update_profile(&self, profile: ProfileUpdate) -> Result<Contact> {
        self.session()?.update_profile(profile).await
    }

    async fn history(&self, chat: &ConversationId, page: HistoryQuery) -> Result<HistoryPage> {
        self.session()?.history(chat, page).await
    }

    async fn archive_id(&self) -> Result<Option<String>> {
        let archive = self.session()?.history_archive().await?;
        Ok(archive.map(|a| a.id.clone()))
    }

    async fn archive_has_outgoing(&self, chat: &ConversationId) -> Result<bool> {
        self.session()?.archive_has_outgoing(chat).await
    }

    async fn reread_archive(&self, messages: &[Message]) -> Result<Vec<Message>> {
        self.session()?.reread_archive(messages).await
    }

    async fn mark_archive_read(&self, messages: &[ArchiveRef]) -> Result<Vec<ArchiveState>> {
        self.session()?.read_states(messages, true).await
    }

    async fn archive_state(&self, messages: &[ArchiveRef]) -> Result<Vec<ArchiveState>> {
        self.session()?.read_states(messages, false).await
    }

    async fn attachment(
        &self,
        _chat: &ConversationId,
        attachment: &Attachment,
        fresh: bool,
    ) -> Result<Media> {
        self.session()?.attachment(attachment, fresh).await
    }

    async fn request_backfill(
        &self,
        chat: &ConversationId,
        message: &MessageRef,
        ids: &[String],
    ) -> Result<()> {
        let session = self.session()?;
        if !self
            .features()
            .has(snowdrop_core::backend::Feature::AttachmentBackfill)
        {
            return Ok(());
        }
        session.request_backfill(chat, message, ids).await
    }

    async fn delete_attachments(&self, ids: &[String]) -> Result<usize> {
        let session = self.session()?;
        let can = self
            .features()
            .has(snowdrop_core::backend::Feature::AttachmentDelete);
        if !can || ids.is_empty() {
            return Ok(0);
        }
        session.delete_attachments(ids).await
    }

    async fn avatar(&self, who: &AvatarRef) -> Result<Option<Media>> {
        self.session()?.avatar(who).await
    }

    fn known_avatar(&self, who: &AvatarRef) -> Option<Option<Media>> {
        self.session().ok()?.known_avatar(who)
    }

    async fn sticker(&self, sticker: &StickerContent, fresh: bool) -> Result<Media> {
        self.session()?.sticker(sticker, fresh).await
    }

    async fn sticker_packs(&self) -> Result<Vec<StickerPack>> {
        self.session()?.sticker_packs().await
    }

    async fn sticker_pack(&self, sticker: &StickerContent) -> Result<StickerPack> {
        self.session()?.sticker_pack(sticker).await
    }

    async fn install_sticker_pack(&self, sticker: &StickerContent) -> Result<()> {
        self.session()?.install_sticker_pack(sticker).await
    }

    async fn sync_delete_for_me(
        &self,
        chat: &ConversationId,
        messages: &[MessageRef],
    ) -> Result<()> {
        self.session()?.sync_delete_for_me(chat, messages).await
    }

    async fn start_link(&self) -> Result<String> {
        let reply = self
            .0
            .env
            .call(Call::new("startLink", Params::new()))
            .await?;
        wire::start_link(&reply)
            .map(|link| link.device_link_uri)
            .ok_or_else(|| invalid_response("startLink", false))
    }

    async fn finish_link(&self, uri: &str, device_name: &str) -> Result<Linked> {
        let done = self.finish(uri, device_name).await?;
        let env = &self.0.env;
        env.prefer(&env.name_for(Some(&done.account), done.number.as_deref()));
        Ok(linked(done))
    }

    fn can_relink(&self) -> bool {
        self.0.env.transport.relink().is_some()
    }

    async fn start_relink(&self) -> Result<String> {
        let relink = self.relink()?;
        let account = self.0.env.preferred.borrow().clone();
        let Some(account) = account else {
            return Err(failure(
                ErrorKind::User,
                "There is no account to link again.",
            ));
        };
        relink.begin(&account).await?;
        self.start_link().await
    }

    async fn finish_relink(&self, uri: &str, device_name: &str) -> Result<Linked> {
        let relink = self.relink()?;
        let done = self.finish(uri, device_name).await?;
        if !relink.complete().await? {
            return Err(failure(
                ErrorKind::WrongAccount,
                "That phone is on a different Signal account. Nothing from it was kept. \
                 Remove this computer from its linked devices.",
            ));
        }
        // Still the same account; its phone number may have changed since.
        let preferred = self.0.env.preferred.borrow().clone().unwrap_or_default();
        if let Some(number) = &done.number
            && *number != preferred
            && !is_uuid(&preferred)
        {
            self.0.env.prefer(number);
        }
        Ok(linked(done))
    }

    async fn cancel_relink(&self) -> Result<()> {
        match self.0.env.transport.relink() {
            Some(relink) => relink.cancel().await,
            None => Ok(()),
        }
    }
}
