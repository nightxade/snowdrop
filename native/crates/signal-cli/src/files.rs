//! Attachments, stickers and avatars as bytes: fetched once however many ask, and kept within a
//! budget.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared, WeakShared};
use indexmap::IndexMap;
use snowdrop_core::Result;
use snowdrop_core::backend::{Media, MessageRef};
use snowdrop_core::error::ErrorKind;
use snowdrop_domain::avatar::AvatarRef;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::limits::MAX_ATTACHMENT_BYTES;
use snowdrop_domain::message::{Attachment, StickerContent};
use snowdrop_domain::{ContactId, ConversationId};

use crate::errors::failure;
use crate::media::{
    AVATAR_CACHE_ENTRIES, AVATAR_CONCURRENCY, AVATAR_MISS_TTL_MS, attachment_media, avatar_media,
    decode_base64, is_missing_avatar, sticker_media,
};
use crate::params::Params;
use crate::rpc::{Call, invalid_response};
use crate::session::{Session, gone};
use crate::wire;

const MAX_ENTRIES: usize = 200;
/// A screenful of photos runs a few MB each; this keeps a scroll back usually a hit.
const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;
/// Real avatars are a few hundred KB at most.
const MAX_AVATAR_BASE64: usize = 4 * 1024 * 1024;

pub(crate) type Download<T> = LocalBoxFuture<'static, Result<T>>;

/// Downloads under way, shared by who asks for the same one. Held weakly: one nobody waits for
/// any more is dropped.
pub(crate) struct Flights<T: Clone> {
    running: RefCell<HashMap<String, WeakShared<Download<T>>>>,
}

impl<T: Clone> Default for Flights<T> {
    fn default() -> Self {
        Self {
            running: RefCell::default(),
        }
    }
}

impl<T: Clone + 'static> Flights<T> {
    pub(crate) fn join(
        &self,
        key: &str,
        fresh: bool,
        start: impl FnOnce() -> Download<T>,
    ) -> Shared<Download<T>> {
        let mut running = self.running.borrow_mut();
        let under_way = running
            .get(key)
            .filter(|_| !fresh)
            .and_then(WeakShared::upgrade)
            .filter(|flight| flight.peek().is_none());
        under_way.unwrap_or_else(|| {
            let flight = start().shared();
            running.retain(|_, f| f.upgrade().is_some_and(|f| f.peek().is_none()));
            if let Some(weak) = flight.downgrade() {
                running.insert(key.to_owned(), weak);
            }
            flight
        })
    }

    fn forget(&self, key: &str) {
        self.running.borrow_mut().remove(key);
    }

    fn clear(&self) {
        self.running.borrow_mut().clear();
    }
}

/// Downloaded files, the least recently asked for going first.
#[derive(Default)]
struct Cache {
    entries: IndexMap<String, Media>,
    bytes: usize,
}

impl Cache {
    fn take(&mut self, key: &str) -> Option<Media> {
        let media = self.entries.shift_remove(key)?;
        self.bytes -= media.bytes.len();
        Some(media)
    }

    fn get(&mut self, key: &str) -> Option<Media> {
        let media = self.take(key)?;
        self.put(key, media.clone());
        Some(media)
    }

    fn put(&mut self, key: &str, media: Media) {
        self.take(key);
        self.bytes += media.bytes.len();
        self.entries.insert(key.to_owned(), media);
        while self.entries.len() > MAX_ENTRIES || self.bytes > MAX_CACHE_BYTES {
            let Some((_, oldest)) = self.entries.shift_remove_index(0) else {
                break;
            };
            self.bytes -= oldest.bytes.len();
        }
    }
}

/// A slot among the `getAvatar` calls. Dropped, it goes to the newest who waits: what was asked
/// for last is what is on screen.
struct Permit(Rc<Turns>);

#[derive(Default)]
struct Turns {
    running: Cell<usize>,
    waiting: RefCell<Vec<oneshot::Sender<Permit>>>,
}

impl Drop for Permit {
    fn drop(&mut self) {
        let turns = &self.0;
        turns.running.set(turns.running.get() - 1);
        loop {
            let Some(next) = turns.waiting.borrow_mut().pop() else {
                return;
            };
            if next.is_canceled() {
                continue;
            }
            turns.running.set(turns.running.get() + 1);
            // Refused, it is dropped here and the next one is tried.
            let _ = next.send(Permit(Rc::clone(turns)));
            return;
        }
    }
}

async fn permit(turns: &Rc<Turns>) -> Option<Permit> {
    if turns.running.get() < AVATAR_CONCURRENCY {
        turns.running.set(turns.running.get() + 1);
        return Some(Permit(Rc::clone(turns)));
    }
    let (give, wait) = oneshot::channel();
    turns.waiting.borrow_mut().push(give);
    wait.await.ok()
}

#[derive(Default)]
struct Avatars {
    /// `None`: they have no picture, as of then.
    known: RefCell<IndexMap<String, (Option<Media>, Millis)>>,
    /// Counts changes of a picture, so that an older download is not remembered.
    revisions: RefCell<HashMap<String, u64>>,
    flights: Flights<Option<Media>>,
    turns: Rc<Turns>,
}

impl Avatars {
    #[allow(clippy::option_option, reason = "not known, no picture, or a picture")]
    fn peek(&self, key: &str, now: Millis) -> Option<Option<Media>> {
        let known = self.known.borrow();
        let (media, at) = known.get(key)?;
        let stale = media.is_none() && now - at >= AVATAR_MISS_TTL_MS;
        (!stale).then(|| media.clone())
    }

    fn remember(&self, key: &str, media: Option<Media>, now: Millis) {
        let mut known = self.known.borrow_mut();
        known.shift_remove(key);
        known.insert(key.to_owned(), (media, now));
        while known.len() > AVATAR_CACHE_ENTRIES {
            known.shift_remove_index(0);
        }
    }

    fn revision(&self, key: &str) -> u64 {
        self.revisions.borrow().get(key).copied().unwrap_or(0)
    }

    fn bump(&self, key: &str) {
        *self
            .revisions
            .borrow_mut()
            .entry(key.to_owned())
            .or_default() += 1;
        self.flights.forget(key);
    }
}

#[derive(Default)]
pub(crate) struct Memory {
    cache: RefCell<Cache>,
    flights: Flights<Media>,
    avatars: Avatars,
}

impl Memory {
    pub fn clear(&self) {
        *self.cache.borrow_mut() = Cache::default();
        self.flights.clear();
        self.avatars.known.borrow_mut().clear();
        self.avatars.flights.clear();
        self.avatars.waiting_clear();
    }

    pub fn forget_avatar(&self, who: &AvatarRef) {
        let key = who.key();
        self.avatars.bump(&key);
        self.avatars.known.borrow_mut().shift_remove(&key);
    }

    /// A picture we already hold (one the user just set), or `None` for none.
    pub fn prime_avatar(&self, who: &AvatarRef, media: Option<Media>, now: Millis) {
        let key = who.key();
        self.avatars.bump(&key);
        self.avatars.remember(&key, media, now);
    }
}

impl Avatars {
    /// Who waits for a turn is told there will be none.
    fn waiting_clear(&self) {
        let waiting = self.turns.waiting.take();
        drop(waiting);
    }
}

fn too_large() -> snowdrop_core::Error {
    failure(
        ErrorKind::TooLarge,
        "Attachment is too large to open here; open it on your phone.",
    )
}

/// The bytes of a `data:` URL.
fn from_data_url(url: &str) -> Option<Media> {
    let (head, base64) = url.strip_prefix("data:")?.split_once(";base64,")?;
    Some(Media {
        content_type: head.to_owned(),
        bytes: decode_base64(base64)?.into(),
    })
}

impl Session {
    /// The `data` of a method that answers with a file.
    async fn file_data(&self, what: Call<'_>) -> Result<String> {
        let method = what.method;
        let reply = self.call(what).await?;
        let data = wire::attachment_data(&reply).ok_or_else(|| invalid_response(method, false))?;
        Ok(data.data)
    }

    /// Fetched once however many ask, and kept. `fresh` starts anew.
    async fn cached(
        &self,
        key: String,
        fresh: bool,
        download: impl FnOnce() -> Download<Media>,
    ) -> Result<Media> {
        if fresh {
            self.files.cache.borrow_mut().take(&key);
        } else if let Some(media) = self.files.cache.borrow_mut().get(&key) {
            return Ok(media);
        }
        let flight = self.files.flights.join(&key, fresh, download);
        let media = flight.await?;
        // Disconnected meanwhile: what another account got is not handed out.
        if self.running.borrow().is_none() {
            return Err(gone());
        }
        self.files.cache.borrow_mut().put(&key, media.clone());
        Ok(media)
    }

    pub async fn attachment(
        self: &Rc<Self>,
        attachment: &Attachment,
        fresh: bool,
    ) -> Result<Media> {
        if let Some(media) = attachment.url.as_deref().and_then(from_data_url) {
            return Ok(media);
        }
        if attachment.size.is_some_and(|s| s > MAX_ATTACHMENT_BYTES) {
            return Err(too_large());
        }
        let (session, id) = (Rc::clone(self), attachment.id.clone());
        let content_type = attachment.content_type.clone();
        let download = move || {
            async move {
                let mut params = Params::new();
                params.insert("id".to_owned(), id.into());
                // Large files take a while to come through JSON.
                let call = Call::new("getAttachment", params).within(120);
                let data = session.file_data(call).await?;
                attachment_media(&content_type, &data)
            }
            .boxed_local()
        };
        self.cached(attachment.id.clone(), fresh, download).await
    }

    pub async fn sticker_image(
        self: &Rc<Self>,
        sticker: &StickerContent,
        fresh: bool,
    ) -> Result<Media> {
        let session = Rc::clone(self);
        let (pack, id) = (sticker.pack_id.clone(), sticker.sticker_id);
        let key = format!("sticker:{pack}:{id}");
        let download = move || {
            async move {
                let mut params = Params::new();
                params.insert("packId".to_owned(), pack.into());
                params.insert("stickerId".to_owned(), id.into());
                let call = Call::new("getSticker", params).within(120);
                sticker_media(&session.file_data(call).await?)
            }
            .boxed_local()
        };
        self.cached(key, fresh, download).await
    }

    /// The `getAvatar` selectors that can give this picture, best first; none when we know there
    /// is none. Signal shows the photo the phone shares before the profile photo, except for the
    /// user themselves.
    fn avatar_attempts(&self, who: &AvatarRef) -> Vec<(&'static str, String)> {
        let id: &ContactId = match who {
            AvatarRef::Group(id) => {
                let group = id
                    .parts()
                    .filter(|(kind, _)| *kind == snowdrop_domain::ConversationKind::Group);
                return group
                    .map(|(_, raw)| ("groupId", raw.to_owned()))
                    .into_iter()
                    .collect();
            }
            AvatarRef::Contact(id) => id,
        };
        let directory = self.directory.borrow();
        let contact = directory.contact(id);
        if self.is_self(id.as_str()) || contact.is_some_and(|c| c.is_self) {
            return vec![("profile", id.to_string())];
        }
        let mut attempts = Vec::new();
        if contact.is_some_and(|c| c.in_contacts) {
            attempts.push(("contact", id.to_string()));
        }
        if contact.is_some_and(|c| c.has_avatar) {
            attempts.push(("profile", id.to_string()));
        }
        attempts
    }

    #[allow(clippy::option_option, reason = "what the core's contract answers")]
    pub fn known_avatar(&self, who: &AvatarRef) -> Option<Option<Media>> {
        if self.avatar_attempts(who).is_empty() {
            return Some(None);
        }
        self.files.avatars.peek(&who.key(), self.now())
    }

    pub async fn avatar(self: &Rc<Self>, who: &AvatarRef) -> Result<Option<Media>> {
        let attempts = self.avatar_attempts(who);
        if attempts.is_empty() {
            return Ok(None);
        }
        let key = who.key();
        let avatars = &self.files.avatars;
        if let Some(known) = avatars.peek(&key, self.now()) {
            return Ok(known);
        }
        let revision = avatars.revision(&key);
        let session = Rc::clone(self);
        let flight = avatars.flights.join(&key, false, move || {
            session.download_avatar(attempts).boxed_local()
        });
        let media = flight.await?;
        if avatars.revision(&key) == revision {
            avatars.remember(&key, media.clone(), self.now());
        }
        Ok(media)
    }

    /// One person's sources are tried back to back in a single slot.
    async fn download_avatar(
        self: Rc<Self>,
        attempts: Vec<(&'static str, String)>,
    ) -> Result<Option<Media>> {
        let Some(_permit) = permit(&self.files.avatars.turns).await else {
            return Err(gone());
        };
        for (name, value) in attempts {
            let mut params = Params::new();
            params.insert(name.to_owned(), value.into());
            let call = Call::new("getAvatar", params).within(60);
            match self.file_data(call).await {
                Ok(data) if data.len() > MAX_AVATAR_BASE64 => return Ok(None),
                Ok(data) => {
                    if let Some(media) = avatar_media(&data) {
                        return Ok(Some(media));
                    }
                }
                Err(error) if is_missing_avatar(&error) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(None)
    }

    /// Asks the phone for files that are gone.
    pub async fn request_backfill(
        &self,
        chat: &ConversationId,
        message: &MessageRef,
        ids: &[String],
    ) -> Result<()> {
        let Some((kind, target)) = chat.parts() else {
            return Err(failure(ErrorKind::User, "Not a conversation id"));
        };
        let name = if kind == snowdrop_domain::ConversationKind::Group {
            "groupId"
        } else {
            "recipient"
        };
        let mut params = Params::new();
        params.insert(name.to_owned(), target.into());
        params.insert("targetAuthor".to_owned(), message.author.to_string().into());
        params.insert(
            "targetTimestamp".to_owned(),
            message.sent_at.to_string().into(),
        );
        params.insert("attachmentIds".to_owned(), ids.to_vec().into());
        self.call(Call::new("requestAttachmentBackfill", params))
            .await?;
        Ok(())
    }

    pub async fn delete_attachments(&self, ids: &[String]) -> Result<usize> {
        let mut params = Params::new();
        params.insert("ids".to_owned(), ids.to_vec().into());
        let reply = self.call(Call::new("deleteAttachments", params)).await?;
        let deleted = wire::deleted_attachments(&reply)
            .ok_or_else(|| invalid_response("deleteAttachments", false))?;
        // A count; a negative or fractional one saturates.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "saturating is what is wanted"
        )]
        let deleted = deleted.deleted as usize;
        Ok(deleted)
    }
}
