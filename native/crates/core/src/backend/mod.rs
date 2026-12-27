//! What every transport (the demo, signal-cli) does for the app.
//!
//! An adapter turns its protocol (envelopes, sync messages, JSON-RPC errors) into these calls and
//! events. Nothing above knows which one is running.
//!
//! Dropping a call's future gives up on it. For one that changes something (a send, linking) that
//! says nothing about whether it happened: the request may have left already.

mod event;
mod feature;
mod types;

use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use async_trait::async_trait;
use futures_channel::oneshot;
use snowdrop_domain::avatar::AvatarRef;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{ConnectionStatus, Conversation};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Attachment, Message, StickerContent};
use snowdrop_domain::recipient::RecipientQuery;
use snowdrop_domain::{ContactId, ConversationId, MessageId};

use crate::emitter::Subscription;
use crate::error::{Error, Result};

pub use event::*;
pub use feature::*;
pub use types::*;

/// The transport. Beyond the first group, a call an adapter lacks fails with
/// [`Error::unsupported`]: ask [`ChatBackend::features`] first.
#[async_trait(?Send)]
pub trait ChatBackend {
    /// `"mock"`, `"signal-cli"`: part of the names of what is stored for it.
    fn kind(&self) -> &'static str;
    /// What it can do now. Some of it is known only once connected, see [`Event::FeaturesChanged`].
    fn features(&self) -> Features;
    /// Calls `listener` with every event, in order, from inside the adapter: it must not wait.
    fn subscribe(&self, listener: Rc<dyn Fn(&Event)>) -> Subscription;

    async fn connect(&self) -> Result<()>;
    async fn disconnect(&self) -> Result<()>;
    fn status(&self) -> ConnectionStatus;
    async fn me(&self) -> Result<Contact>;
    async fn contacts(&self) -> Result<Vec<Contact>>;
    async fn conversations(&self) -> Result<Vec<Conversation>>;

    /// Answers with the time Signal gave the message, which is its identity from then on. Fails only
    /// when nobody got it; who missed it is in the answer.
    async fn send(&self, message: SendInput) -> Result<SendResult>;
    async fn edit(&self, edit: EditInput) -> Result<EditResult>;
    async fn react(&self, reaction: ReactInput) -> Result<()>;
    async fn delete_for_everyone(&self, chat: &ConversationId, sent_at: Millis) -> Result<()>;
    async fn set_typing(&self, chat: &ConversationId, typing: bool) -> Result<()>;
    /// Tells the senders (a receipt) and the user's other devices. With `sync_only` just the
    /// devices, or nobody where [`Feature::ReadSync`] is missing. `None`: the backend can't tell.
    async fn mark_read(
        &self,
        chat: &ConversationId,
        messages: &[MessageRef],
        sync_only: bool,
    ) -> Result<Option<ReadSummary>>;

    /// Events are decoded and still wait to be sent on. Being quiet then does not mean being
    /// caught up.
    fn has_pending_events(&self) -> bool {
        false
    }
    /// The event stream up to `cursor` is stored: a restart may go on after it. A lost call only
    /// brings events a second time.
    fn acknowledge(&self, _cursor: &str) {}

    // Feature::AdminDelete
    async fn admin_delete(&self, _chat: &ConversationId, _message: &MessageRef) -> Result<()> {
        Err(Error::unsupported("admin_delete"))
    }
    // Feature::Pins
    async fn pin(&self, _pin: PinInput) -> Result<()> {
        Err(Error::unsupported("pin"))
    }
    // Feature::Polls. Starting one is a send.
    async fn vote_poll(&self, _vote: PollVoteInput) -> Result<()> {
        Err(Error::unsupported("vote_poll"))
    }
    async fn end_poll(&self, _chat: &ConversationId, _sent_at: Millis) -> Result<()> {
        Err(Error::unsupported("end_poll"))
    }
    // Feature::ConversationSettings
    async fn set_expire_timer(&self, _chat: &ConversationId, _seconds: u32) -> Result<()> {
        Err(Error::unsupported("set_expire_timer"))
    }

    // Feature::Groups
    /// Changes nothing if Signal refuses.
    async fn update_group(&self, _chat: &ConversationId, _change: GroupChange) -> Result<()> {
        Err(Error::unsupported("update_group"))
    }
    async fn create_group(&self, _group: NewGroup) -> Result<Conversation> {
        Err(Error::unsupported("create_group"))
    }
    /// The last admin names who takes over. The group goes from this device too.
    async fn leave_group(&self, _chat: &ConversationId, _new_admins: &[ContactId]) -> Result<()> {
        Err(Error::unsupported("leave_group"))
    }

    // Feature::Lookup
    /// Asks the server whether this is someone on Signal. They are told nothing.
    async fn look_up(&self, _query: RecipientQuery) -> Result<Lookup> {
        Err(Error::unsupported("look_up"))
    }
    // Feature::MessageRequests
    async fn answer_request(&self, _chat: &ConversationId, _answer: RequestAnswer) -> Result<()> {
        Err(Error::unsupported("answer_request"))
    }
    // Feature::Blocking
    async fn set_blocked(&self, _chat: &ConversationId, _blocked: bool) -> Result<()> {
        Err(Error::unsupported("set_blocked"))
    }

    // Feature::SafetyNumbers
    /// `None`: no key yet, so nothing to compare.
    async fn safety_number(&self, _contact: &ContactId) -> Result<Option<SafetyNumber>> {
        Err(Error::unsupported("safety_number"))
    }
    /// Marks the key verified, if `digits`, which the user compared, is still its number.
    async fn verify_identity(&self, _contact: &ContactId, _digits: &str) -> Result<()> {
        Err(Error::unsupported("verify_identity"))
    }
    /// Accepts the current key without comparing it: "send anyway", and "clear verification".
    async fn approve_identity(&self, _contact: &ContactId) -> Result<()> {
        Err(Error::unsupported("approve_identity"))
    }

    // Feature::ContactSync
    async fn sync_contacts(&self) -> Result<()> {
        Err(Error::unsupported("sync_contacts"))
    }
    // Feature::PhonePrivacy
    async fn phone_privacy(&self) -> Result<PhonePrivacy> {
        Err(Error::unsupported("phone_privacy"))
    }
    // Feature::PhonePrivacyUpdate
    async fn update_phone_privacy(&self, _change: PhonePrivacyChange) -> Result<()> {
        Err(Error::unsupported("update_phone_privacy"))
    }
    // Feature::Profile
    /// Answers with the profile as it now is.
    async fn update_profile(&self, _profile: ProfileUpdate) -> Result<Contact> {
        Err(Error::unsupported("update_profile"))
    }

    // Feature::History
    async fn history(&self, _chat: &ConversationId, _page: HistoryQuery) -> Result<HistoryPage> {
        Err(Error::unsupported("history"))
    }

    // Feature::HistoryArchive
    /// `None`: nothing to import. Another id means another archive, from linking again.
    async fn archive_id(&self) -> Result<Option<String>> {
        Ok(None)
    }
    /// Whether the archive has a real message from the user here. Slow: never on the way to a
    /// started app.
    async fn archive_has_outgoing(&self, _chat: &ConversationId) -> Result<bool> {
        Err(Error::unsupported("archive_has_outgoing"))
    }
    /// Reads stored messages from the archive again. What it can't supply is missing.
    async fn reread_archive(&self, _messages: &[Message]) -> Result<Vec<Message>> {
        Err(Error::unsupported("reread_archive"))
    }
    /// Starts the timers of imported messages that were just seen. Nobody is told.
    async fn mark_archive_read(&self, _messages: &[ArchiveRef]) -> Result<Vec<ArchiveState>> {
        Err(Error::unsupported("mark_archive_read"))
    }
    /// Like [`ChatBackend::mark_archive_read`], but only asks.
    async fn archive_state(&self, _messages: &[ArchiveRef]) -> Result<Vec<ArchiveState>> {
        Err(Error::unsupported("archive_state"))
    }

    // Feature::Attachments
    /// The bytes of a received file. `fresh`: not from a cache, for a retry the user asked for.
    async fn attachment(
        &self,
        _chat: &ConversationId,
        _attachment: &Attachment,
        _fresh: bool,
    ) -> Result<Media> {
        Err(Error::unsupported("attachment"))
    }
    // Feature::AttachmentBackfill
    /// Asks the phone for files that are gone. It answers with [`Event::Backfill`].
    async fn request_backfill(
        &self,
        _chat: &ConversationId,
        _message: &MessageRef,
        _ids: &[String],
    ) -> Result<()> {
        Err(Error::unsupported("request_backfill"))
    }
    // Feature::AttachmentDelete
    /// Removes what is kept for files that left the app for good; answers how many there were.
    async fn delete_attachments(&self, _ids: &[String]) -> Result<usize> {
        Ok(0)
    }

    // Feature::Avatars
    /// `None`: they have no picture.
    async fn avatar(&self, _who: &AvatarRef) -> Result<Option<Media>> {
        Err(Error::unsupported("avatar"))
    }
    /// What [`ChatBackend::avatar`] would answer, if that is known without asking.
    fn known_avatar(&self, _who: &AvatarRef) -> Option<Option<Media>> {
        None
    }

    // Feature::StickerImages
    /// Fails while the sticker's pack is unknown here.
    async fn sticker(&self, _sticker: &StickerContent, _fresh: bool) -> Result<Media> {
        Err(Error::unsupported("sticker"))
    }
    // Feature::Stickers
    /// The installed packs. One that can't be read is left out.
    async fn sticker_packs(&self) -> Result<Vec<StickerPack>> {
        Err(Error::unsupported("sticker_packs"))
    }
    /// The pack a sticker is from. This does not install it.
    async fn sticker_pack(&self, _sticker: &StickerContent) -> Result<StickerPack> {
        Err(Error::unsupported("sticker_pack"))
    }
    // Feature::StickerPackInstall
    /// The phone gets the pack too, so only ever for the user's own click.
    async fn install_sticker_pack(&self, _sticker: &StickerContent) -> Result<()> {
        Err(Error::unsupported("install_sticker_pack"))
    }

    // Feature::DeleteSync
    /// Has the user's other devices delete these too. Nobody else is told.
    async fn sync_delete_for_me(
        &self,
        _chat: &ConversationId,
        _messages: &[MessageRef],
    ) -> Result<()> {
        Ok(())
    }

    // Feature::DeviceLinking
    /// Starts linking this computer; answers with the address to show as a QR code.
    async fn start_link(&self) -> Result<String> {
        Err(Error::unsupported("start_link"))
    }
    /// Waits for the phone to scan it.
    async fn finish_link(&self, _uri: &str, _device_name: &str) -> Result<Linked> {
        Err(Error::unsupported("finish_link"))
    }
    /// A refused account can be linked again: the adapter runs the signal-cli that holds it.
    fn can_relink(&self) -> bool {
        false
    }
    async fn start_relink(&self) -> Result<String> {
        Err(Error::unsupported("start_relink"))
    }
    /// Takes only the same account ([`crate::ErrorKind::WrongAccount`] otherwise, keeping nothing).
    async fn finish_relink(&self, _uri: &str, _device_name: &str) -> Result<Linked> {
        Err(Error::unsupported("finish_relink"))
    }
    /// Gives up: everything is as it was.
    async fn cancel_relink(&self) -> Result<()> {
        Ok(())
    }
}

/// Where a picked file's bytes are.
#[derive(Clone, PartialEq, Eq)]
pub enum FileData {
    Memory(Arc<[u8]>),
    /// A file of the user's, read when it is sent.
    Disk(PathBuf),
}

impl FileData {
    pub fn size(&self) -> io::Result<u64> {
        match self {
            Self::Memory(bytes) => Ok(bytes.len() as u64),
            Self::Disk(path) => Ok(std::fs::metadata(path)?.len()),
        }
    }

    /// Slow for a file on the disk: not for the thread the window is on.
    pub fn read(&self) -> io::Result<Arc<[u8]>> {
        match self {
            Self::Memory(bytes) => Ok(Arc::clone(bytes)),
            Self::Disk(path) => Ok(std::fs::read(path)?.into()),
        }
    }

    /// Like [`FileData::read`], on a thread of its own if that is slow.
    pub async fn load(self) -> io::Result<Arc<[u8]>> {
        if let Self::Memory(bytes) = self {
            return Ok(bytes);
        }
        let (answer, wait) = oneshot::channel();
        std::thread::Builder::new().spawn(move || answer.send(self.read()))?;
        wait.await
            .unwrap_or_else(|_| Err(io::Error::other("the reader stopped")))
    }
}

/// Names a stored message in the archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveRef {
    pub id: MessageId,
    pub cursor: String,
}
