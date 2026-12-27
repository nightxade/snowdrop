//! Pictures and videos, looked at one by one over the whole window.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use snowdrop_domain::attachments::{AttachmentKind, attachment_kind};
use snowdrop_domain::message::Attachment;

use super::{Attached, File, FileState, Files, Offer};

/// One of those that can be looked at.
#[derive(Clone)]
pub struct Frame {
    /// Its own among them, for as long as it is there.
    pub key: String,
    /// The files of its message.
    pub all: Rc<Attached>,
    pub file: Attachment,
    pub caption: String,
}

// It has names of people and files.
impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frame").finish_non_exhaustive()
    }
}

impl Frame {
    /// The pictures and videos of a message. `by` is whose they are.
    pub fn of_message(all: &Rc<Attached>, by: &str) -> Vec<Self> {
        let count = all.media().count();
        let caption = |at: usize| match (by, count) {
            (by, 1) => by.to_owned(),
            ("", _) => format!("{} of {count}", at + 1),
            (by, _) => format!("{by} · {} of {count}", at + 1),
        };
        let frame = |(at, file): (usize, &Attachment)| Self {
            key: file.id.clone(),
            all: Rc::clone(all),
            file: file.clone(),
            caption: caption(at),
        };
        all.media().enumerate().map(frame).collect()
    }

    /// Whether `now`, of the same message, is this one once that went out.
    fn is_sent_as(&self, now: &Self) -> bool {
        let place = |frame: &Self| {
            let mut files = frame.all.files.iter();
            files.position(|file| file.id == frame.file.id)
        };
        self.all.is_sent_as(&now.all) && place(self) == place(now)
    }
}

/// What is looked at once the one on show is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnceGone {
    /// The one that has its place, if there is one.
    Next,
    Nothing,
}

/// Only the one being looked at is fetched. An own picture is shown as it was sent, not as the
/// smaller one in the chat.
#[derive(Debug)]
pub struct Viewer {
    files: Files,
    frames: RefCell<Vec<Frame>>,
    once_gone: OnceGone,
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
    /// Begins with the one known as `key`. `changed` is called when its state is another, not for
    /// what is done here.
    pub fn new(
        files: &Files,
        frames: Vec<Frame>,
        key: &str,
        once_gone: OnceGone,
        changed: impl Fn() + 'static,
    ) -> Self {
        let at = frames.iter().position(|frame| frame.key == key);
        let this = Self {
            files: files.clone(),
            frames: RefCell::new(frames),
            once_gone,
            at: Cell::new(at.unwrap_or(0)),
            file: RefCell::default(),
            changed: Changed(Rc::new(changed)),
        };
        this.fetch();
        this
    }

    fn fetch(&self) {
        // The one before stops loading first.
        self.file.take();
        let file = self.shown().map(|frame| {
            let changed = self.changed.clone();
            let changed = move || changed.0();
            self.files.show_whole(&frame.all, &frame.file, changed)
        });
        self.file.replace(file);
    }

    fn shown(&self) -> Option<Frame> {
        self.frames.borrow().get(self.at.get()).cloned()
    }

    fn count(&self) -> usize {
        self.frames.borrow().len()
    }

    /// How many come after the one on show.
    pub fn left(&self) -> usize {
        self.count().saturating_sub(self.at.get() + 1)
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

    /// They are others than before. False if there is nothing left to look at.
    pub fn follow(&self, now: Vec<Frame>) -> bool {
        let was = self.shown();
        let before = self.frames.replace(now);
        let Some(was) = was else { return false };
        drop(before);
        let find = |is: &dyn Fn(&Frame) -> bool| {
            let frames = self.frames.borrow();
            let at = frames.iter().position(is)?;
            Some((at, frames[at].clone()))
        };
        if let Some((at, frame)) = find(&|frame| frame.key == was.key) {
            self.at.set(at);
            if let Some(file) = &*self.file.borrow() {
                file.set_held(frame.all.held);
            }
            return true;
        }
        if self.once_gone == OnceGone::Nothing {
            return false;
        }
        if let Some((at, frame)) = find(&|frame| was.is_sent_as(frame)) {
            self.at.set(at);
            if let Some(file) = &*self.file.borrow() {
                file.is_sent_as(&frame.file);
            }
            return true;
        }
        let Some(last) = self.count().checked_sub(1) else {
            return false;
        };
        self.at.set(self.at.get().min(last));
        self.fetch();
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
        self.shown()?.file.file_name
    }

    pub fn says(&self) -> Viewing {
        let shown = self.shown();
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
        let is_video = |frame: &Frame| attachment_kind(&frame.file) == AttachmentKind::Video;
        let is_video = shown.as_ref().is_some_and(is_video);
        let (name, caption) = shown
            .map(|f| (f.file.file_name, f.caption))
            .unwrap_or_default();
        Viewing {
            title: name.unwrap_or_else(|| "Attachment".to_owned()),
            caption,
            is_one_of_many: self.count() > 1,
            is_video,
            missing: missing.map(|says| (says, offer)),
        }
    }
}
