//! What every service works on.

use std::fmt;
use std::rc::Rc;

use snowdrop_domain::message::{Attachment, StickerContent};
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_domain::{ContactId, ConversationId};

use crate::Archive;
use crate::backend::{ChatBackend, Feature, HistoryPage, HistoryQuery, Media};
use crate::closing::Closing;
use crate::error::{Error, ErrorKind, Result};
use crate::runtime::Runtime;
use crate::store::Store;
use crate::stores::contacts::Contacts;
use crate::stores::conversations::Conversations;
use crate::stores::identities::Identities;
use crate::stores::local::Local;
use crate::stores::message_requests::request_state;
use crate::stores::messages::Messages;
use crate::stores::privacy::{EffectivePrivacy, effective_privacy};
use crate::stores::session::Session;
use crate::stores::settings::Settings;
use crate::stores::typing::Typing;
use crate::stores::ui::Ui;

/// Everything the window shows is in here.
#[derive(Clone, Debug, Default)]
pub struct Stores {
    pub contacts: Store<Contacts>,
    pub conversations: Store<Conversations>,
    pub identities: Store<Identities>,
    pub local: Store<Local>,
    pub messages: Store<Messages>,
    pub session: Store<Session>,
    pub settings: Store<Settings>,
    pub typing: Store<Typing>,
    pub ui: Store<Ui>,
}

pub struct App {
    pub runtime: Runtime,
    pub backend: Rc<dyn ChatBackend>,
    pub archive: Archive,
    pub stores: Stores,
    /// Ends the wait for a slow send, history page or download.
    pub closing: Closing,
}

impl fmt::Debug for App {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("App").finish_non_exhaustive()
    }
}

/// What a wait that the closing app ended answers with.
pub(super) fn closed() -> Error {
    Error::new(ErrorKind::Aborted, "the app is closing")
}

impl App {
    pub fn can(&self, feature: Feature) -> bool {
        self.backend.features().has(feature)
    }

    /// A page of the backend's history, unless the app closes first.
    pub async fn remote_history(
        &self,
        chat: &ConversationId,
        page: HistoryQuery,
    ) -> Result<HistoryPage> {
        self.closing
            .unless_closed(self.backend.history(chat, page))
            .await
            .unwrap_or_else(|| Err(closed()))
    }

    /// The bytes of a file the backend has, unless the app closes first.
    pub async fn remote_file(
        &self,
        chat: &ConversationId,
        file: &Attachment,
        fresh: bool,
    ) -> Result<Media> {
        self.closing
            .unless_closed(self.backend.attachment(chat, file, fresh))
            .await
            .unwrap_or_else(|| Err(closed()))
    }

    /// The picture of a sticker, unless the app closes first.
    pub async fn remote_sticker(&self, sticker: &StickerContent) -> Result<Media> {
        self.closing
            .unless_closed(self.backend.sticker(sticker, false))
            .await
            .unwrap_or_else(|| Err(closed()))
    }

    pub fn self_id(&self) -> Option<ContactId> {
        self.stores.session.get().self_id().cloned()
    }

    pub fn is_self(&self, who: &ContactId) -> bool {
        self.stores.session.get().self_id() == Some(who)
    }

    pub fn request_state(&self, chat: &ConversationId) -> MessageRequestState {
        request_state(
            &self.stores.conversations.get(),
            &self.stores.contacts.get(),
            &self.stores.local.get(),
            self.stores.session.get().self_id(),
            chat,
        )
    }

    pub fn privacy(&self) -> EffectivePrivacy {
        effective_privacy(
            &self.stores.settings.get().behaviour,
            self.stores.session.get().phone_privacy,
        )
    }
}
