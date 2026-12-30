//! What was shared in a chat, a tab for each kind, newest first: pictures and videos, sounds, links
//! and other files. A tab reads the history once it is looked at, a page at a time.

use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::MessageRef;
use snowdrop_core::stores::messages::{Messages, Window};
use snowdrop_core::{Emitter, Subscription, Task};
use snowdrop_domain::attachments::{AttachmentKind, attachment_kind, format_bytes, is_voice_note};
use snowdrop_domain::gallery::{
    GalleryContent, GalleryItem, gallery_items_of, group_gallery_by_date, has_gallery_items,
};
use snowdrop_domain::ids::Seq;
use snowdrop_domain::message::{Attachment, LinkPreview, MessageStatus};
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ConversationId, Message, MessageId};

pub use snowdrop_domain::gallery::GalleryKind;

use crate::each_minute::EachMinute;
use crate::files::{Attached, Frame, is_held, is_media};
use crate::look::Look;
use crate::message::clock_of;
use crate::preview::shown_host;
use crate::until::Until;

const PAGE: usize = 40;

/// The tabs, in their order.
pub const TABS: [(GalleryKind, &str); 4] = [
    (GalleryKind::Media, "Media"),
    (GalleryKind::Audio, "Audio"),
    (GalleryKind::Links, "Links"),
    (GalleryKind::Files, "Files"),
];

/// What a tab with nothing in it says.
pub const fn nothing_for(kind: GalleryKind) -> (&'static str, &'static str) {
    match kind {
        GalleryKind::Media => (
            "No media",
            "Photos, videos, and GIFs that you send and receive will appear here",
        ),
        GalleryKind::Audio => (
            "No audio",
            "Voice messages and audio files that you send and receive will appear here",
        ),
        GalleryKind::Links => (
            "No links",
            "Links that you send and receive will appear here",
        ),
        GalleryKind::Files => (
            "No files",
            "Files that you send and receive will appear here",
        ),
    }
}

/// Something that was shared.
#[derive(Clone, PartialEq, Eq)]
pub struct Shared {
    /// Its own for as long as it is there.
    pub key: String,
    pub message: MessageId,
    /// "You", or their name.
    pub author: String,
    pub when: String,
    pub what: SharedWhat,
}

#[derive(Clone, PartialEq, Eq)]
pub enum SharedWhat {
    /// One of the files of its message.
    File {
        all: Rc<Attached>,
        file: Attachment,
    },
    Link(SharedLink),
}

#[derive(Clone, PartialEq, Eq)]
pub struct SharedLink {
    pub url: String,
    /// "example.com", as it would be looked up.
    pub host: String,
    pub title: Option<String>,
    /// To be fetched like any file of the message.
    pub picture: Option<Attached>,
    /// Someone's in a message request: it leads nowhere yet.
    pub held: bool,
}

// They have names, addresses and what a message says.
impl fmt::Debug for Shared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shared").finish_non_exhaustive()
    }
}

impl fmt::Debug for SharedWhat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::File { .. } => "File",
            Self::Link(_) => "Link",
        })
    }
}

impl fmt::Debug for SharedLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedLink").finish_non_exhaustive()
    }
}

impl Shared {
    fn of(look: &Look<'_>, dates: &DateFormat, item: &GalleryItem<'_>) -> Self {
        let message = item.message;
        let own = look.session.self_id() == Some(&message.author_id);
        let author = if own {
            "You"
        } else {
            look.contacts.display_name(&message.author_id)
        };
        let what = match item.content {
            GalleryContent::Attachment(file) => SharedWhat::File {
                all: Rc::new(Attached {
                    chat: message.conversation_id.clone(),
                    message: MessageRef::to(message),
                    files: message.attachments.as_slice().into(),
                    pending: message.status == MessageStatus::Pending,
                    held: is_held(look, &message.conversation_id, &message.author_id),
                }),
                file: file.clone(),
            },
            GalleryContent::Link(link) => SharedWhat::Link(SharedLink::of(look, message, link)),
        };
        Self {
            key: item.key.clone(),
            message: message.id.clone(),
            author: author.to_owned(),
            when: dates.message(message.received_at, look.now, clock_of(look)),
            what,
        }
    }

    /// What it is called.
    pub fn title(&self) -> &str {
        match &self.what {
            SharedWhat::Link(link) => link.title.as_deref().unwrap_or(&link.host),
            SharedWhat::File { file, .. } => {
                let kind = attachment_kind(file);
                if kind == AttachmentKind::Audio && is_voice_note(file) {
                    return "Voice message";
                }
                file.file_name.as_deref().unwrap_or(match kind {
                    AttachmentKind::Image => "photo",
                    AttachmentKind::Video => "video",
                    AttachmentKind::Audio => "Audio",
                    AttachmentKind::File => "Untitled file",
                })
            }
        }
    }

    /// Who shared it and when, and how large it is or where it leads.
    pub fn about(&self) -> String {
        let (before, after) = match &self.what {
            SharedWhat::Link(link) => (Some(link.host.clone()), None),
            SharedWhat::File { file, .. } => {
                let size = file.size.map(format_bytes);
                match attachment_kind(file) {
                    AttachmentKind::File => (size, None),
                    _ => (None, size),
                }
            }
        };
        let words = [
            before,
            Some(self.author.clone()),
            Some(self.when.clone()),
            after,
        ];
        let words: Vec<String> = words.into_iter().flatten().collect();
        words.join(" · ")
    }
}

impl SharedThen {
    /// Those of `all` that the viewer can show, in their order.
    pub fn frames(all: &[Self]) -> Vec<Frame> {
        let items = all.iter().flat_map(|then| &then.items);
        let frame = |shared: &Shared| match &shared.what {
            SharedWhat::File { all, file } if is_media(file) => Some(Frame {
                key: shared.key.clone(),
                all: Rc::clone(all),
                file: file.clone(),
                caption: format!("{} · {}", shared.author, shared.when),
            }),
            _ => None,
        };
        items.filter_map(frame).collect()
    }
}

impl SharedLink {
    fn of(look: &Look<'_>, message: &Message, link: &LinkPreview) -> Self {
        let held = is_held(look, &message.conversation_id, &message.author_id);
        Self {
            url: link.url.clone(),
            host: shown_host(&link.url),
            title: link.title.clone(),
            picture: link.image.as_ref().map(|picture| Attached {
                chat: message.conversation_id.clone(),
                message: MessageRef::to(message),
                files: Rc::new([picture.clone()]),
                pending: false,
                held,
            }),
            held,
        }
    }
}

/// What was shared around the same time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedThen {
    pub key: String,
    /// "Today", "September 2026"
    pub label: String,
    pub items: Vec<Shared>,
}

/// What comes after the last one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum More {
    None,
    Some,
    Loading,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tab {
    Loading,
    Failed,
    Empty,
    Here(Vec<SharedThen>, More),
}

/// What is known of one tab.
#[derive(Default)]
struct Pages {
    /// Newest first.
    messages: Vec<Rc<Message>>,
    /// There is nothing older.
    done: bool,
    failed: bool,
    loading: bool,
    /// The page on its way.
    work: Option<Task>,
}

struct Inner {
    app: Rc<Snowdrop>,
    dates: Rc<DateFormat>,
    chat: ConversationId,
    kind: Cell<GalleryKind>,
    tabs: [RefCell<Pages>; 4],
    /// What the chat held when this was opened: the history has those. Only what arrives later is
    /// taken from the chat.
    known: HashSet<MessageId>,
    changed: Emitter<()>,
}

/// The gallery of one chat, for as long as it is open.
pub struct Gallery {
    inner: Rc<Inner>,
    _watching: Vec<Subscription>,
    _each_minute: EachMinute,
}

impl fmt::Debug for Gallery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gallery").finish_non_exhaustive()
    }
}

fn place(kind: GalleryKind) -> usize {
    let at = TABS.iter().position(|(own, _)| *own == kind);
    at.unwrap_or_default()
}

impl Gallery {
    pub fn new(app: &Rc<Snowdrop>, dates: &Rc<DateFormat>, chat: &ConversationId) -> Self {
        let stores = &app.stores;
        let known = {
            let messages = stores.messages.get();
            let messages = messages.window(chat).into_iter().flat_map(Window::messages);
            messages.map(|message| message.id.clone()).collect()
        };
        let inner = Rc::new(Inner {
            app: Rc::clone(app),
            dates: Rc::clone(dates),
            chat: chat.clone(),
            kind: Cell::new(GalleryKind::Media),
            tabs: Default::default(),
            known,
            changed: Emitter::default(),
        });
        let of = Rc::downgrade(&inner);
        let follow = stores.messages.subscribe(move || {
            if let Some(inner) = of.upgrade() {
                inner.follow();
            }
        });
        // Names, whether the chat was accepted, and what is "today".
        let again = || {
            let of = Rc::downgrade(&inner);
            move || {
                if let Some(inner) = of.upgrade() {
                    inner.changed.emit(&());
                }
            }
        };
        let watching = vec![
            follow,
            stores.contacts.subscribe(again()),
            stores.local.subscribe(again()),
            stores.conversations.subscribe(again()),
        ];
        let each_minute = EachMinute::new(&app.app().runtime, again());
        inner.load(GalleryKind::Media);
        Self {
            inner,
            _watching: watching,
            _each_minute: each_minute,
        }
    }

    /// What there is to see may be another now.
    pub fn changed(&self) -> &Emitter<()> {
        &self.inner.changed
    }

    pub fn kind(&self) -> GalleryKind {
        self.inner.kind.get()
    }

    pub fn show(&self, kind: GalleryKind) {
        if self.inner.kind.replace(kind) == kind {
            return;
        }
        let is_new = {
            let pages = self.inner.tabs[place(kind)].borrow();
            !pages.done && !pages.failed && pages.messages.is_empty()
        };
        if is_new {
            self.inner.load(kind);
        }
        self.inner.changed.emit(&());
    }

    /// Reads the next page of this tab, or the one that could not be read. Nothing happens while
    /// one is on its way, or after the last.
    pub fn load_more(&self) {
        if self.inner.load(self.kind()) {
            self.inner.changed.emit(&());
        }
    }

    pub fn tab(&self) -> Tab {
        let inner = &self.inner;
        let kind = self.kind();
        let pages = inner.tabs[place(kind)].borrow();
        let app = &inner.app;
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let items: Vec<_> = pages
            .messages
            .iter()
            .flat_map(|message| gallery_items_of(message, kind))
            .collect();
        if items.is_empty() {
            return match &*pages {
                Pages { failed: true, .. } => Tab::Failed,
                Pages { done: true, .. } => Tab::Empty,
                _ => Tab::Loading,
            };
        }
        let more = match &*pages {
            Pages { done: true, .. } => More::None,
            Pages { failed: true, .. } => More::Failed,
            Pages { loading: true, .. } => More::Loading,
            _ => More::Some,
        };
        let then = group_gallery_by_date(items, look.now, &inner.dates).into_iter();
        let then = then.map(|section| SharedThen {
            key: section.key(),
            items: section
                .items
                .iter()
                .map(|item| Shared::of(&look, &inner.dates, item))
                .collect(),
            label: section.label,
        });
        Tab::Here(then.collect(), more)
    }
}

impl Inner {
    /// Says whether there was something to do.
    fn load(self: &Rc<Self>, kind: GalleryKind) -> bool {
        let tab = &self.tabs[place(kind)];
        let before = {
            let mut pages = tab.borrow_mut();
            if pages.done || pages.loading {
                return false;
            }
            (pages.loading, pages.failed) = (true, false);
            pages.messages.last().and_then(|last| last.seq)
        };
        let until = Until::default();
        let (chat, scan) = (self.chat.clone(), until.scan());
        let read = self
            .app
            .app()
            .archive
            .run(move |history| history.media(&chat, kind, before, PAGE, &mut scan()));
        let of = Rc::downgrade(self);
        let work = async move {
            let read = read.await;
            drop(until);
            let Some(this) = of.upgrade() else { return };
            {
                let mut pages = this.tabs[place(kind)].borrow_mut();
                pages.loading = false;
                match read {
                    Ok(page) => {
                        pages.done = page.len() < PAGE;
                        let have: HashSet<_> =
                            pages.messages.iter().map(|m| m.id.clone()).collect();
                        let page = page.into_iter().filter(|m| !have.contains(&m.id));
                        pages.messages.extend(page.map(Rc::new));
                    }
                    Err(error) => {
                        log::warn!("reading what was shared failed: {:?}", error.kind);
                        pages.failed = true;
                    }
                }
            }
            // What was deleted meanwhile is not shown.
            this.reconcile(kind);
            this.changed.emit(&());
        };
        let work = self.app.app().runtime.spawn(work);
        tab.borrow_mut().work = Some(work);
        true
    }

    /// The chat is another now: what arrived is added, what was deleted goes.
    fn follow(&self) {
        let mut changed = false;
        for (kind, _) in TABS {
            changed |= self.reconcile(kind) && kind == self.kind.get();
        }
        if changed {
            self.changed.emit(&());
        }
    }

    fn reconcile(&self, kind: GalleryKind) -> bool {
        let messages = self.app.stores.messages.get();
        let mut pages = self.tabs[place(kind)].borrow_mut();
        // One that was not looked at, or has a page on its way, does so when that is here.
        let begun = pages.done || pages.failed || !pages.messages.is_empty();
        if !begun || pages.loading {
            return false;
        }
        let done = pages.done;
        reconcile(
            &mut pages.messages,
            kind,
            done,
            &messages,
            &self.chat,
            &self.known,
        )
    }
}

fn seq_of(message: &Message) -> f64 {
    message.seq.map_or(f64::INFINITY, Seq::get)
}

/// Brings what was read, newest first, up to date with the chat, which holds a part of the history
/// without gaps. Says whether anything is another.
fn reconcile(
    shared: &mut Vec<Rc<Message>>,
    kind: GalleryKind,
    done: bool,
    messages: &Messages,
    chat: &ConversationId,
    known: &HashSet<MessageId>,
) -> bool {
    let gone: HashSet<&MessageId> = messages.gone().iter().collect();
    let window = messages.window(chat).map_or(&[][..], Window::messages);
    let ends = window
        .first()
        .zip(window.last())
        .map(|(first, last)| (seq_of(first), seq_of(last)));
    let mut changed = false;
    shared.retain_mut(|message| {
        if let Some(now) = window.iter().find(|now| now.id == message.id) {
            if !has_gallery_items(now, kind) {
                changed = true;
                return false;
            }
            let same = now.attachments == message.attachments
                && now.previews == message.previews
                && now.status == message.status;
            if !same {
                *message = Rc::clone(now);
                changed = true;
            }
            return true;
        }
        // One on its way is only in the chat, and goes by another name once it is sent.
        let at = seq_of(message);
        let is_missed = ends.is_some_and(|(first, last)| first <= at && at <= last);
        let stays = message.seq.is_some() && !is_missed && !gone.contains(&message.id);
        changed |= !stays;
        stays
    });
    let have: HashSet<MessageId> = shared.iter().map(|m| m.id.clone()).collect();
    let oldest = shared.last().map(|message| seq_of(message));
    for now in window {
        let is_new = !known.contains(&now.id) && !have.contains(&now.id);
        // What is older than the pages so far comes with those.
        let is_later = done || oldest.is_some_and(|oldest| seq_of(now) >= oldest);
        if is_new && is_later && has_gallery_items(now, kind) {
            shared.push(Rc::clone(now));
            changed = true;
        }
    }
    if changed {
        // Those that are on their way stay in the order they were sent.
        shared.sort_by(|a, b| {
            let by_seq = seq_of(b).total_cmp(&seq_of(a));
            by_seq.then_with(|| Reverse(a.sent_at).cmp(&Reverse(b.sent_at)))
        });
    }
    changed
}

#[cfg(test)]
mod tests {
    use snowdrop_domain::ids::Millis;

    use super::*;

    fn chat() -> ConversationId {
        ConversationId::group("g")
    }

    fn photo(at: i32) -> Message {
        Message {
            seq: Some(Seq::from(at)),
            attachments: vec![Attachment {
                id: format!("p{at}"),
                content_type: "image/png".to_owned(),
                ..Attachment::default()
            }],
            ..Message::new(chat(), "ana".into(), Millis::from(at))
        }
    }

    fn holding(window: impl IntoIterator<Item = Message>) -> Messages {
        let mut messages = Messages::default();
        messages.replace_window(&chat(), window.into_iter().collect(), false, false);
        messages
    }

    /// The places of what is shared after `shared` was brought up to date.
    fn after(
        shared: &[Message],
        kind: GalleryKind,
        done: bool,
        messages: &Messages,
        known: &[Message],
    ) -> (Vec<Millis>, bool) {
        let mut shared: Vec<_> = shared.iter().cloned().map(Rc::new).collect();
        let known = known.iter().map(|m| m.id.clone()).collect();
        let changed = reconcile(&mut shared, kind, done, messages, &chat(), &known);
        (shared.iter().map(|m| m.sent_at).collect(), changed)
    }

    const MEDIA: GalleryKind = GalleryKind::Media;

    #[test]
    fn nothing_changes_where_nothing_happened() {
        let shared = [photo(3), photo(2)];
        let window = holding([photo(1), photo(2), photo(3)]);
        let known = [photo(1), photo(2), photo(3)];
        assert_eq!(
            after(&shared, MEDIA, true, &window, &known),
            (vec![3, 2], false)
        );
        let (still, changed) = after(&shared, MEDIA, true, &holding([]), &[]);
        assert_eq!((still, changed), (vec![3, 2], false));
    }

    #[test]
    fn what_was_deleted_or_lost_its_files_goes() {
        let deleted = Message {
            deleted: true,
            ..photo(1)
        };
        let shared = [photo(2), photo(1)];
        let window = holding([deleted.clone(), photo(2)]);
        let known = [photo(1), photo(2)];
        assert_eq!(after(&shared, MEDIA, true, &window, &known).0, [2]);
        let bare = Message {
            attachments: Vec::new(),
            ..photo(2)
        };
        let window = holding([photo(1), bare]);
        assert_eq!(after(&shared, MEDIA, true, &window, &known).0, [1]);
    }

    #[test]
    fn what_the_chat_misses_between_others_is_gone() {
        let shared = [photo(3), photo(2), photo(1)];
        let window = holding([photo(1), photo(3)]);
        assert_eq!(after(&shared, MEDIA, true, &window, &shared).0, [3, 1]);
    }

    #[test]
    fn at_the_ends_only_what_was_removed_is_gone() {
        let shared = [photo(5), photo(4), photo(1)];
        let mut window = holding([photo(4), photo(5)]);
        window.remove(&chat(), &[photo(5).id]);
        // The oldest was never there.
        assert_eq!(after(&shared, MEDIA, true, &window, &shared).0, [4, 1]);
        let scrolled = holding([photo(4)]);
        assert_eq!(after(&shared, MEDIA, true, &scrolled, &shared).0, [5, 4, 1]);
    }

    #[test]
    fn what_arrives_comes_first() {
        let window = holding([photo(3), photo(9)]);
        assert_eq!(
            after(&[photo(3)], MEDIA, false, &window, &[photo(3)]),
            (vec![9, 3], true)
        );
    }

    #[test]
    fn what_is_older_than_the_pages_comes_with_those() {
        let window = holding([photo(4), photo(10)]);
        let shared = [photo(10)];
        assert_eq!(after(&shared, MEDIA, false, &window, &shared).0, [10]);
        assert_eq!(after(&shared, MEDIA, true, &window, &shared).0, [10, 4]);
    }

    #[test]
    fn one_on_its_way_is_there_once() {
        let pending = Message {
            id: MessageId::pending("n"),
            seq: None,
            ..photo(9)
        };
        let known = [photo(3)];
        let window = holding([photo(3), pending.clone()]);
        assert_eq!(after(&known, MEDIA, true, &window, &known).0, [9, 3]);
        // It was sent, and is known by another name.
        let window = holding([photo(3), photo(9)]);
        let shared = [pending, photo(3)];
        assert_eq!(after(&shared, MEDIA, true, &window, &known).0, [9, 3]);
    }

    #[test]
    fn a_link_is_only_among_the_links() {
        let link = Message {
            attachments: Vec::new(),
            previews: Some(vec![LinkPreview {
                url: "https://example.com/".to_owned(),
                title: None,
                description: None,
                image: None,
            }]),
            ..photo(4)
        };
        let window = holding([link]);
        assert_eq!(after(&[], GalleryKind::Links, true, &window, &[]).0, [4]);
        assert!(after(&[], MEDIA, true, &window, &[]).0.is_empty());
    }
}
