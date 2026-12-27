//! The files that are to go with the next message of each chat. They are kept for as long as the
//! app runs, and with their chat: they are still there when the user comes back to it.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{FileData, OutgoingFile};
use snowdrop_core::{Store, Subscription};
use snowdrop_domain::ConversationId;
use snowdrop_domain::limits::{
    AttachmentProblem, MAX_ATTACHMENTS, attachment_problem, rejected_files_message,
};

use super::recording::Recorded;
use crate::voice::Wave;

pub(super) const VOICE_ALONE: &str = "A voice message must have only one attachment.";

/// Tells a staged file from the others, also from another one with its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StagedId(u64);

impl StagedId {
    pub const fn number(self) -> u64 {
        self.0
    }
}

/// A file the user chose.
#[derive(Clone, PartialEq, Eq)]
pub struct Picked {
    pub file: OutgoingFile,
    pub bytes: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub struct StagedFile {
    pub id: StagedId,
    pub file: OutgoingFile,
    pub bytes: u64,
    /// Of a voice note, which goes alone.
    pub wave: Option<Rc<Wave>>,
}

/// Quiet about what it is.
impl fmt::Debug for Picked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Picked").finish_non_exhaustive()
    }
}

impl fmt::Debug for StagedFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("StagedFile").field(&self.id).finish()
    }
}

impl StagedFile {
    /// It gets a picture in the composer. Never a drawing (SVG), which can hold anything.
    pub fn is_picture(&self) -> bool {
        let kind = &self.file.content_type;
        kind.starts_with("image/") && kind != "image/svg+xml"
    }
}

type Chats = BTreeMap<ConversationId, Rc<[StagedFile]>>;

/// Cheap to clone.
#[derive(Clone)]
pub struct Staging(Rc<Inner>);

struct Inner {
    chats: Store<Chats>,
    made: Cell<u64>,
    _watching: Subscription,
}

impl fmt::Debug for Staging {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Staging").finish_non_exhaustive()
    }
}

impl Staging {
    pub fn new(app: &Rc<Snowdrop>) -> Self {
        let chats: Store<Chats> = Store::default();
        let (of, held) = (Rc::downgrade(app), chats.clone());
        let watching = app.stores.conversations.subscribe(move || {
            if let Some(app) = of.upgrade() {
                forget_deleted(&app, &held);
            }
        });
        Self(Rc::new(Inner {
            chats,
            made: Cell::default(),
            _watching: watching,
        }))
    }

    pub fn files(&self, chat: &ConversationId) -> Rc<[StagedFile]> {
        self.0.chats.get().get(chat).cloned().unwrap_or_default()
    }

    /// Calls `changed` with the files of a chat, now and whenever they are others.
    pub fn watch(
        &self,
        chat: &ConversationId,
        changed: impl Fn(&Rc<[StagedFile]>) + 'static,
    ) -> Subscription {
        let chat = chat.clone();
        let of = move |chats: &Chats| chats.get(&chat).cloned().unwrap_or_default();
        self.0.chats.watch(of, changed)
    }

    fn set(&self, chat: &ConversationId, files: Vec<StagedFile>) {
        self.0.chats.update(|chats| {
            if files.is_empty() {
                chats.remove(chat);
            } else {
                chats.insert(chat.clone(), files.into());
            }
        });
    }

    fn new_id(&self) -> StagedId {
        let id = self.0.made.get();
        self.0.made.set(id + 1);
        StagedId(id)
    }

    /// The recording that waits to be sent.
    pub fn voice(&self, chat: &ConversationId) -> Option<StagedFile> {
        let files = self.files(chat);
        files.iter().find(|file| file.wave.is_some()).cloned()
    }

    /// A recording as a file, which waits for nothing yet.
    pub(super) fn voice_note(&self, recorded: &Recorded) -> StagedFile {
        StagedFile {
            id: self.new_id(),
            bytes: recorded.mp3.len() as u64,
            file: OutgoingFile {
                name: "voice-note.mp3".to_owned(),
                content_type: "audio/mpeg".to_owned(),
                data: FileData::Memory(Arc::clone(&recorded.mp3)),
                size: None,
                voice_note: true,
            },
            wave: Some(Rc::new(recorded.wave())),
        }
    }

    /// It is in place of all the others.
    pub(super) fn keep(&self, chat: &ConversationId, voice: StagedFile) {
        self.set(chat, vec![voice]);
    }

    /// Adds the files that can be sent. The answer says why the others can't.
    pub(super) fn add(&self, chat: &ConversationId, picked: Vec<Picked>) -> Option<String> {
        let mut files = self.files(chat).to_vec();
        if self.voice(chat).is_some() && !picked.is_empty() {
            return Some(VOICE_ALONE.to_owned());
        }
        let mut refused = Vec::new();
        for Picked { file, bytes } in picked {
            let is_full = files.len() >= MAX_ATTACHMENTS;
            let problem = attachment_problem(bytes);
            let problem = problem.or(is_full.then_some(AttachmentProblem::TooMany));
            if let Some(problem) = problem {
                refused.push((file.name, problem));
                continue;
            }
            let id = self.new_id();
            files.push(StagedFile {
                id,
                file,
                bytes,
                wave: None,
            });
        }
        self.set(chat, files);
        let refused: Vec<_> = refused.iter().map(|(name, why)| (&**name, *why)).collect();
        (!refused.is_empty()).then(|| rejected_files_message(&refused))
    }

    pub fn remove(&self, chat: &ConversationId, id: StagedId) {
        let mut files = self.files(chat).to_vec();
        files.retain(|file| file.id != id);
        self.set(chat, files);
    }

    /// How large a picture is, which is known once it was drawn: whoever gets it keeps a place of
    /// that shape for it.
    pub fn measured(&self, chat: &ConversationId, id: StagedId, size: (u32, u32)) {
        let mut files = self.files(chat).to_vec();
        let file = files.iter_mut().find(|file| file.id == id);
        if let Some(file) = file.filter(|staged| staged.file.size != Some(size)) {
            file.file.size = Some(size);
            self.set(chat, files);
        }
    }

    /// They are sent.
    pub(super) fn clear(&self, chat: &ConversationId) {
        if !self.files(chat).is_empty() {
            self.set(chat, Vec::new());
        }
    }

    /// Unless the user chose others meanwhile.
    pub(super) fn put_back(&self, chat: &ConversationId, files: &[StagedFile]) {
        if self.files(chat).is_empty() && !files.is_empty() {
            self.set(chat, files.to_vec());
        }
    }
}

/// A chat the user deleted takes its files along. One that only left the list keeps them: it is
/// the same chat when it comes back.
fn forget_deleted(app: &Snowdrop, chats: &Store<Chats>) {
    let gone: Vec<ConversationId> = {
        let (known, local) = (app.stores.conversations.get(), app.stores.local.get());
        let is_gone = |chat: &&ConversationId| known.get(chat).is_none() && local.is_deleted(chat);
        chats.get().keys().filter(is_gone).cloned().collect()
    };
    if !gone.is_empty() {
        chats.update(|chats| chats.retain(|chat, _| !gone.contains(chat)));
    }
}
