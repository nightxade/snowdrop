//! The pictures and videos of a message, looked at one by one over the whole window.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use snowdrop_domain::attachments::{AttachmentKind, attachment_kind};
use snowdrop_domain::message::Attachment;

use super::{Attached, File, FileState, Files, Offer};

/// Only the one being looked at is fetched. An own picture is shown as it was sent, not as the
/// smaller one in the chat.
#[derive(Debug)]
pub struct Viewer {
    files: Files,
    all: RefCell<Rc<Attached>>,
    /// Whose they are.
    by: String,
    at: Cell<usize>,
    file: RefCell<Option<File>>,
    changed: Changed,
}

#[derive(Clone)]
struct Changed(Rc<dyn Fn()>);

impl std::fmt::Debug for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Changed")
    }
}

/// What is around the picture.
#[derive(Clone, PartialEq, Eq)]
pub struct Viewing {
    pub title: String,
    pub caption: String,
    /// There are others to go to.
    pub is_one_of_many: bool,
    pub is_video: bool,
    /// What stands in the place of the picture, and what can be done about it.
    pub missing: Option<(&'static str, Option<Offer>)>,
}

// It has names of people and files.
impl std::fmt::Debug for Viewing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Viewing").field(&self.missing).finish()
    }
}

impl Viewer {
    /// Begins with the file known as `id`. `changed` is called when its state is another, not for
    /// what is done here.
    pub fn new(
        files: &Files,
        all: Rc<Attached>,
        id: &str,
        by: String,
        changed: impl Fn() + 'static,
    ) -> Self {
        let at = all.media().position(|file| file.id == id).unwrap_or(0);
        let this = Self {
            files: files.clone(),
            all: RefCell::new(all),
            by,
            at: Cell::new(at),
            file: RefCell::default(),
            changed: Changed(Rc::new(changed)),
        };
        this.fetch();
        this
    }

    fn fetch(&self) {
        // The one before stops loading first.
        self.file.take();
        let all = Rc::clone(&self.all.borrow());
        let file = all.media().nth(self.at.get()).map(|file| {
            let changed = self.changed.clone();
            self.files.show_whole(&all, file, move || changed.0())
        });
        self.file.replace(file);
    }

    fn count(&self) -> usize {
        self.all.borrow().media().count()
    }

    pub fn next(&self) {
        self.go_to(self.at.get() + 1);
    }

    pub fn previous(&self) {
        self.go_to(self.at.get() + self.count().saturating_sub(1));
    }

    /// After the last one comes the first.
    fn go_to(&self, at: usize) {
        let count = self.count();
        if count > 1 {
            self.at.set(at % count);
            self.fetch();
        }
    }

    /// The message is another than before. False if there is nothing left to look at.
    pub fn follow(&self, now: &Rc<Attached>) -> bool {
        let at = self.at.get();
        let before = self.all.replace(Rc::clone(now));
        let Some(was) = before.media().nth(at) else {
            return false;
        };
        let is_sent = before.is_sent_as(now);
        let same = |file: &Attachment| file.id == was.id;
        if let Some(at) = now.media().position(same) {
            self.at.set(at);
        } else if let Some(sent) = now.media().nth(at).filter(|_| is_sent) {
            if let Some(file) = &*self.file.borrow() {
                file.is_sent_as(sent);
            }
        } else {
            let count = now.media().count();
            if count == 0 {
                return false;
            }
            self.at.set(at.min(count - 1));
            self.fetch();
        }
        if let Some(file) = &*self.file.borrow() {
            file.set_held(now.held);
        }
        true
    }

    /// Does what is offered.
    pub fn accept(&self) {
        if let Some(file) = &*self.file.borrow() {
            file.accept();
        }
    }

    /// What is here can't be shown.
    pub fn is_unreadable(&self) {
        if let Some(file) = &*self.file.borrow() {
            file.is_unreadable();
        }
    }

    pub fn state(&self) -> FileState {
        let file = self.file.borrow();
        file.as_ref().map_or(FileState::Unavailable, File::state)
    }

    /// The name of the file, if it has one.
    pub fn file_name(&self) -> Option<String> {
        let all = self.all.borrow();
        all.media().nth(self.at.get())?.file_name.clone()
    }

    pub fn says(&self) -> Viewing {
        let all = self.all.borrow();
        let (at, count) = (self.at.get(), all.media().count());
        let shown = all.media().nth(at);
        let offer = self.file.borrow().as_ref().and_then(File::offer);
        let missing = match self.state() {
            FileState::Ready(_) => None,
            FileState::Loading => Some("Loading attachment…"),
            FileState::FromPhone => Some("Getting it from your phone…"),
            FileState::Unavailable => Some("Not available on this device"),
            FileState::Held => Some("Not downloaded yet"),
            FileState::Failed(_) if offer == Some(Offer::FromPhone) => Some("Not on this device"),
            FileState::Failed(why) => Some(why.label()),
        };
        let name = shown.and_then(|file| file.file_name.clone());
        Viewing {
            title: name.unwrap_or_else(|| "Attachment".to_owned()),
            caption: match (self.by.as_str(), count) {
                (by, 0 | 1) => by.to_owned(),
                ("", _) => format!("{} of {count}", at + 1),
                (by, _) => format!("{by} · {} of {count}", at + 1),
            },
            is_one_of_many: count > 1,
            is_video: shown.is_some_and(|file| attachment_kind(file) == AttachmentKind::Video),
            missing: missing.map(|says| (says, offer)),
        }
    }
}
