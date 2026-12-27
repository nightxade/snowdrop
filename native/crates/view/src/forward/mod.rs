//! Forwarding messages: up to five chats are picked, and a message that can change is looked over
//! before it goes.

mod draft;
mod out;
mod send;
mod targets;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::Emitter;
use snowdrop_core::backend::MessageRef;
use snowdrop_core::stores::ui::ToastKind;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_domain::attachments::{AttachmentKind, attachment_kind, format_bytes};
use snowdrop_domain::forward::{MAX_FORWARD_TARGETS, is_forwardable};
use snowdrop_domain::text::trim;
use snowdrop_domain::{ConversationId, Message, MessageId};

use crate::face::Face;
use crate::files::{Attached, Failure, File, FileState, Files, Offer};
use crate::look::Look;
use draft::{Draft, Edit, place};
use out::name_list;
use send::{Progress, send_to_all};
use targets::{Found, Target, search, targets};

/// Where the user is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Pick,
    /// The text can be changed, and what comes with it left out.
    Edit,
}

/// The dialog. Dropped, it no longer shows how the sending goes; that sees itself through.
pub struct Forwarding(Rc<Inner>);

struct Inner {
    app: Rc<Snowdrop>,
    files: Files,
    order: Rc<TitleOrder>,
    chat: ConversationId,
    ids: Vec<MessageId>,
    /// As they were when last seen: one that is out of the loaded part of the chat is still here.
    messages: RefCell<Vec<Rc<Message>>>,
    edits: RefCell<HashMap<MessageId, Edit>>,
    loads: RefCell<BTreeMap<FileKey, Load>>,
    step: Cell<Step>,
    picked: RefCell<Vec<ConversationId>>,
    notice: RefCell<Option<String>>,
    failure: RefCell<Option<String>>,
    sending: Cell<bool>,
    progress: RefCell<HashMap<ConversationId, Progress>>,
    closed: Cell<bool>,
    changed: Emitter<()>,
}

/// A file of a message.
pub type FileKey = (MessageId, String);

struct Load {
    file: File,
    /// The phone was asked for it without a word from the user: they do want it now. Once only.
    asked: Cell<bool>,
}

/// What the dialog shows, apart from the list.
#[derive(Clone, PartialEq, Eq)]
pub struct ForwardView {
    pub step: Step,
    pub description: String,
    pub messages: Vec<Forwarded>,
    /// Why a chat was not picked.
    pub notice: Option<String>,
    /// What went wrong with sending.
    pub failure: Option<String>,
    /// The names of the picked chats.
    pub names: Option<String>,
    /// How many are picked, of how many: for a screen reader.
    pub count: String,
    pub hint: Option<String>,
    /// The button leads to the next step; otherwise it sends.
    pub goes_on: bool,
    pub ready: bool,
    pub sending: bool,
}

/// A message that is forwarded.
#[derive(Clone, PartialEq, Eq)]
pub struct Forwarded {
    pub id: MessageId,
    pub from: String,
    pub sticker: Option<String>,
    /// To read.
    pub plain: String,
    /// To change, as Markdown.
    pub text: String,
    pub files: Vec<ForwardedFile>,
    /// The title of the link's card.
    pub card: Option<String>,
    pub editable: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ForwardedFile {
    pub key: FileKey,
    pub name: String,
    pub kind: FileKind,
    pub says: String,
    pub state: Fetched,
    pub can_retry: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Voice,
    Picture,
    Video,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fetched {
    Coming,
    Here,
    Failed,
}

/// A line of the list of chats.
#[derive(Clone, PartialEq, Eq)]
pub enum Listed {
    Heading(&'static str),
    Chat(ListedChat),
}

#[derive(Clone, PartialEq, Eq)]
pub struct ListedChat {
    pub chat: ConversationId,
    pub title: String,
    /// Which characters of the title were searched for, in UTF-16 units.
    pub marks: Vec<usize>,
    pub about: String,
    pub face: Face,
    pub picked: bool,
}

/// They have names and words of messages.
macro_rules! quiet {
    ($($name:ident),+) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )+};
}
quiet!(
    Forwarding,
    ForwardView,
    Forwarded,
    ForwardedFile,
    Listed,
    ListedChat
);

impl Drop for Forwarding {
    fn drop(&mut self) {
        self.0.closed.set(true);
    }
}

impl Forwarding {
    /// `None` if there is nothing to forward.
    pub fn new(
        files: &Files,
        order: &Rc<TitleOrder>,
        chat: &ConversationId,
        messages: &[MessageId],
    ) -> Option<Self> {
        let this = Self(Rc::new(Inner {
            app: Rc::clone(files.app()),
            files: files.clone(),
            order: Rc::clone(order),
            chat: chat.clone(),
            ids: messages.to_vec(),
            messages: RefCell::default(),
            edits: RefCell::default(),
            loads: RefCell::default(),
            step: Cell::default(),
            picked: RefCell::default(),
            notice: RefCell::default(),
            failure: RefCell::default(),
            sending: Cell::default(),
            progress: RefCell::default(),
            closed: Cell::default(),
            changed: Emitter::default(),
        }));
        this.refresh().then_some(this)
    }

    /// Something of it is another now.
    pub fn changed(&self) -> &Emitter<()> {
        &self.0.changed
    }

    /// Looks at the messages again. False once the dialog is over, as one of them was deleted: its
    /// words must not go out any more.
    pub fn refresh(&self) -> bool {
        let this = &self.0;
        if this.is_gone() {
            this.app.tell(ToastKind::Info, "This message was deleted");
            return false;
        }
        this.look_again();
        this.fetch_files();
        !this.drafts().is_empty()
    }

    pub fn view(&self) -> ForwardView {
        let this = &self.0;
        let drafts = this.drafts();
        let targets = this.targets();
        let picked = this.picked_of(&targets);
        let names: Vec<_> = picked
            .iter()
            .map(|target| match target.unavailable {
                Some(_) => format!("{} (unavailable)", target.title),
                None => target.title.clone(),
            })
            .collect();
        let names = name_list(&names);
        let step = this.step.get();
        let goes_on = this.goes_on(&drafts);
        let is_picked = !this.picked.borrow().is_empty();
        let sending = this.sending.get();
        ForwardView {
            step,
            description: match step {
                Step::Pick => {
                    format!("Choose up to {MAX_FORWARD_TARGETS} chats to forward to.")
                }
                Step::Edit => format!("Review the message, then send it to {names}."),
            },
            hint: this.hint(&drafts, &picked, goes_on),
            count: format!("{} of {MAX_FORWARD_TARGETS} chosen", picked.len()),
            names: (!picked.is_empty()).then_some(names),
            ready: is_picked && !sending && (goes_on || this.is_ready(&drafts)),
            messages: drafts.iter().map(|draft| this.forwarded(draft)).collect(),
            notice: this.notice.borrow().clone(),
            failure: this.failure.borrow().clone(),
            goes_on,
            sending,
        }
    }

    /// The chats that match `query`, or all of them for none.
    pub fn list(&self, query: &str) -> Vec<Listed> {
        let targets = self.0.targets();
        let picked = self.0.picked.borrow();
        let found = search(query, &targets);
        let listed = |found: &Found<'_>| {
            Listed::Chat(ListedChat {
                chat: found.target.chat.clone(),
                title: found.target.title.clone(),
                marks: found.marks.clone(),
                about: found.target.about(),
                face: found.target.face.clone(),
                picked: picked.contains(&found.target.chat),
            })
        };
        if !trim(query).is_empty() {
            return found.iter().map(listed).collect();
        }
        let (chats, contacts): (Vec<_>, Vec<_>) =
            found.iter().partition(|found| found.target.begun);
        let mut list = Vec::with_capacity(found.len() + 2);
        for (heading, part) in [("Recent chats", chats), ("Contacts", contacts)] {
            if !part.is_empty() {
                list.push(Listed::Heading(heading));
                list.extend(part.into_iter().map(listed));
            }
        }
        list
    }

    /// Said in place of a list with nothing in it.
    pub fn nothing(query: &str) -> String {
        match trim(query) {
            "" => "No chats to forward to yet.".to_owned(),
            query => format!("No chats match “{query}”."),
        }
    }

    /// Picks a chat, or takes it back.
    pub fn toggle(&self, chat: &ConversationId) {
        let this = &self.0;
        this.failure.take();
        let targets = this.targets();
        let Some(target) = targets.iter().find(|target| target.chat == *chat) else {
            return;
        };
        let mut picked = this.picked.borrow_mut();
        // One that was picked can always be taken back, also when nothing can be sent there now.
        let notice = if let Some(at) = picked.iter().position(|one| one == chat) {
            picked.remove(at);
            None
        } else if let Some(why) = target.unavailable {
            Some(format!("{}: {why}.", target.title))
        } else if picked.len() >= MAX_FORWARD_TARGETS {
            Some(format!(
                "You can forward to {MAX_FORWARD_TARGETS} chats at most."
            ))
        } else {
            picked.push(chat.clone());
            None
        };
        drop(picked);
        this.notice.replace(notice);
        this.changed.emit(&());
    }

    /// The user searches for something else: what was said of the last chat is no longer about it.
    pub fn searched(&self) {
        if self.0.notice.take().is_some() {
            self.0.changed.emit(&());
        }
    }

    /// What was typed in place of the message's text.
    pub fn write(&self, text: &str) {
        let first = self.0.drafts().into_iter().next();
        if let Some(draft) = first.filter(|draft| draft.editable) {
            self.0.failure.take();
            self.edit(&draft.id, |edit| edit.text = Some(text.to_owned()));
        }
    }

    pub fn leave_out(&self, (message, file): &FileKey) {
        self.edit(message, |edit| {
            edit.without.insert(file.clone());
        });
    }

    pub fn leave_card_out(&self, message: &MessageId) {
        self.edit(message, |edit| edit.without_preview = true);
    }

    fn edit(&self, message: &MessageId, change: impl FnOnce(&mut Edit)) {
        change(
            self.0
                .edits
                .borrow_mut()
                .entry(message.clone())
                .or_default(),
        );
        self.0.changed.emit(&());
    }

    /// Fetches a file again, or asks the phone again if it is the phone's to give.
    pub fn retry(&self, key: &FileKey) {
        let loads = self.0.loads.borrow();
        if let Some(load) = loads.get(key) {
            load.file.accept();
        }
    }

    pub fn back(&self) {
        if !self.0.sending.get() {
            self.0.step.set(Step::Pick);
            self.0.changed.emit(&());
        }
    }

    /// Does what the main button is for.
    pub fn go_on(&self) {
        let view = self.view();
        if !view.ready {
            return;
        }
        if view.goes_on {
            self.0.step.set(Step::Edit);
            self.0.changed.emit(&());
        } else {
            self.send();
        }
    }

    fn send(&self) {
        let this = Rc::clone(&self.0);
        this.sending.set(true);
        this.failure.take();
        this.changed.emit(&());
        let drafts = this.drafts();
        let targets = this.targets();
        let picked: Vec<Target> = this.picked_of(&targets).into_iter().cloned().collect();
        let runtime = self.0.app.app().runtime.clone();
        let work = async move {
            let items = this.items(&drafts).await;
            let progress = this.progress.borrow().clone();
            let outcomes = send_to_all(&this.app, &picked, &items, &progress).await;
            this.sent(&picked, items.len(), outcomes);
        };
        runtime.spawn(work).detach();
    }
}

impl Inner {
    fn is_gone(&self) -> bool {
        let messages = self.app.stores.messages.get();
        self.ids.iter().any(|id| {
            let there = messages.message(&self.chat, id);
            there.map_or_else(|| messages.gone().contains(id), |message| message.deleted)
        })
    }

    fn look_again(&self) {
        let seen: Vec<_> = {
            let before = self.messages.borrow();
            let messages = self.app.stores.messages.get();
            let last = |id: &MessageId| before.iter().find(|message| message.id == *id);
            let ids = self.ids.iter();
            ids.filter_map(|id| messages.message(&self.chat, id).or_else(|| last(id)))
                .cloned()
                .collect()
        };
        self.messages.replace(seen);
    }

    fn drafts(&self) -> Vec<Draft> {
        let contacts = self.app.stores.contacts.get();
        let edits = self.edits.borrow();
        let messages = self.messages.borrow();
        let mut messages: Vec<_> = messages.iter().filter(|m| is_forwardable(m)).collect();
        messages.sort_by(|a, b| place(a).total_cmp(&place(b)));
        let name = |who: &_| contacts.display_name(who).to_owned();
        let drafts = messages.into_iter();
        drafts
            .map(|message| Draft::of(message, edits.get(&message.id), &name))
            .collect()
    }

    fn targets(&self) -> Vec<Target> {
        let app = &self.app;
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        targets(&look, &self.order)
    }

    fn picked_of<'a>(&self, targets: &'a [Target]) -> Vec<&'a Target> {
        let picked = self.picked.borrow();
        let find = |chat: &ConversationId| targets.iter().find(|target| target.chat == *chat);
        picked.iter().filter_map(find).collect()
    }

    // The files

    /// All of them at once. One that is left out meanwhile comes for nothing.
    fn fetch_files(self: &Rc<Self>) {
        for message in &*self.messages.borrow() {
            // Forwarding someone's file is asking for it, whether they were let in or not.
            let all = Attached {
                chat: self.chat.clone(),
                message: MessageRef::to(message),
                files: message.attachments.as_slice().into(),
                pending: false,
                held: false,
            };
            for file in &message.attachments {
                let key = (message.id.clone(), file.id.clone());
                if message.sticker.is_some() || self.loads.borrow().contains_key(&key) {
                    continue;
                }
                let (this, of) = (Rc::downgrade(self), key.clone());
                let file = self.files.show(&all, file, move || {
                    if let Some(this) = this.upgrade() {
                        this.fetched(&of);
                    }
                });
                let asked = Cell::new(false);
                self.loads.borrow_mut().insert(key, Load { file, asked });
            }
        }
    }

    fn fetched(&self, key: &FileKey) {
        if let Some(load) = self.loads.borrow().get(key)
            && load.file.offer() == Some(Offer::FromPhone)
            && !load.asked.replace(true)
        {
            // This calls here again.
            load.file.accept();
            return;
        }
        self.changed.emit(&());
    }

    fn file_states<'a>(&'a self, drafts: &'a [Draft]) -> impl Iterator<Item = FileState> + 'a {
        drafts
            .iter()
            .flat_map(|draft| draft.files.iter().map(|file| self.state(draft, file)))
    }

    fn state(&self, draft: &Draft, file: &draft::File) -> FileState {
        let key = (draft.id.clone(), file.attachment.id.clone());
        let loads = self.loads.borrow();
        loads
            .get(&key)
            .map_or(FileState::Loading, |load| load.file.state())
    }

    // What is said

    fn is_waiting(&self, drafts: &[Draft]) -> bool {
        self.file_states(drafts)
            .any(|state| fetched_of(&state) == Fetched::Coming)
    }

    fn is_broken(&self, drafts: &[Draft]) -> bool {
        self.file_states(drafts)
            .any(|state| fetched_of(&state) == Fetched::Failed)
    }

    fn is_ready(&self, drafts: &[Draft]) -> bool {
        !self.is_waiting(drafts) && !self.is_broken(drafts) && drafts.iter().all(Draft::has_content)
    }

    fn goes_on(&self, drafts: &[Draft]) -> bool {
        self.step.get() == Step::Pick && matches!(drafts, [only] if only.editable)
    }

    fn hint(&self, drafts: &[Draft], picked: &[&Target], goes_on: bool) -> Option<String> {
        let gone = picked
            .iter()
            .find_map(|target| Some((&target.title, target.unavailable?)));
        let hint = if !goes_on && self.is_waiting(drafts) {
            "Waiting for the attachments to download."
        } else if self.is_broken(drafts) {
            "Remove the attachment that couldn’t be downloaded to go on."
        } else if !goes_on && !drafts.iter().all(Draft::has_content) {
            "There is nothing left to send."
        } else if let Some((title, why)) = gone {
            return Some(format!("{title}: {why}. It will be skipped."));
        } else if picked.iter().any(|target| target.request) {
            "Forwarding to a message request accepts it."
        } else {
            return None;
        };
        Some(hint.to_owned())
    }

    fn forwarded(&self, draft: &Draft) -> Forwarded {
        let contacts = self.app.stores.contacts.get();
        let files = draft.files.iter().map(|file| {
            let state = self.state(draft, file);
            let failure = match &state {
                FileState::Failed(why) => Some(*why),
                // Nothing here can fetch it, which nobody knew before.
                FileState::Unavailable | FileState::Held => Some(Failure::Download),
                _ => None,
            };
            let size = file.attachment.size.map(format_bytes);
            ForwardedFile {
                key: (draft.id.clone(), file.attachment.id.clone()),
                name: file.name.clone(),
                kind: if file.voice_note {
                    FileKind::Voice
                } else {
                    match attachment_kind(&file.attachment) {
                        AttachmentKind::Image => FileKind::Picture,
                        AttachmentKind::Video => FileKind::Video,
                        _ => FileKind::Other,
                    }
                },
                says: match (&state, failure) {
                    (_, Some(why)) => why.detail().to_owned(),
                    (FileState::Loading, _) => "Downloading…".to_owned(),
                    (FileState::FromPhone, _) => "Getting it from your phone…".to_owned(),
                    _ => size.unwrap_or_default(),
                },
                state: fetched_of(&state),
                can_retry: failure.is_some_and(Failure::can_retry),
            }
        });
        let sticker = draft.sticker.as_ref().map(|sticker| {
            let emoji = sticker.emoji.as_deref().filter(|emoji| !emoji.is_empty());
            emoji.map_or_else(|| "Sticker".to_owned(), |emoji| format!("Sticker {emoji}"))
        });
        Forwarded {
            id: draft.id.clone(),
            from: contacts.display_name(&draft.author).to_owned(),
            sticker,
            plain: draft.plain.clone(),
            text: draft.text.clone(),
            files: files.collect(),
            card: draft
                .card()
                .map(|card| card.title.clone().unwrap_or_else(|| card.url.clone())),
            editable: draft.editable,
        }
    }
}

const fn fetched_of(state: &FileState) -> Fetched {
    match state {
        FileState::Loading | FileState::FromPhone => Fetched::Coming,
        FileState::Ready(_) => Fetched::Here,
        FileState::Held | FileState::Failed(_) | FileState::Unavailable => Fetched::Failed,
    }
}
