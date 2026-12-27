//! The menus of chats, spaces, folders, categories and messages, as they are at the moment they
//! open.

mod message;

use std::time::Duration;

use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_app::commands::sign_out_label;
use snowdrop_core::backend::Feature;
use snowdrop_core::commands::core_ids;
use snowdrop_core::stores::conversations::is_muted;
use snowdrop_core::stores::spaces::{CategoryId, FolderId, RailEntry, Space, SpaceId, SpacesData};
use snowdrop_core::stores::ui::Modal;
use snowdrop_core::stores::views::Organisation;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::groups::can_edit_group_info;
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::{ContactId, ConversationId, MessageId};

pub use message::{copy_markdown, copy_text, count_words, message_menu};

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(60 * 60);

const MUTES: [(&str, Option<Duration>); 5] = [
    ("For 15 minutes", Some(MINUTE.saturating_mul(15))),
    ("For 1 hour", Some(HOUR)),
    ("For 8 hours", Some(HOUR.saturating_mul(8))),
    ("For 24 hours", Some(HOUR.saturating_mul(24))),
    ("Until I turn it back on", None),
];

/// In seconds.
const TIMERS: [(&str, u32); 8] = [
    ("Off", 0),
    ("30 seconds", 30),
    ("5 minutes", 5 * 60),
    ("1 hour", 60 * 60),
    ("8 hours", 8 * 60 * 60),
    ("1 day", 24 * 60 * 60),
    ("1 week", 7 * 24 * 60 * 60),
    ("4 weeks", 28 * 24 * 60 * 60),
];

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Item(Item),
    Submenu(Submenu),
    /// A line between groups of entries.
    Separator,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub icon: Option<Glyph>,
    /// The keys that do the same.
    pub hint: Option<String>,
    /// Whether it is the one in use, for an entry that says so.
    pub checked: Option<bool>,
    /// Takes something away.
    pub danger: bool,
    pub disabled: bool,
    pub choice: Choice,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Submenu {
    pub label: &'static str,
    pub icon: Glyph,
    pub disabled: bool,
    pub entries: Vec<Entry>,
}

/// What choosing an entry does.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Act(Action),
    /// Puts `text` on the clipboard and says that `what` was copied.
    Copy {
        text: String,
        what: &'static str,
    },
    /// Says how long this text is.
    CountWords(String),
    /// Has the user pick an emoji to react to a message with.
    PickReaction(MessageId),
    /// Has the user choose files for the message they write.
    PickFiles,
    WritePoll,
    RecordVoice,
    /// Shows what was shared in the open chat.
    ShowGallery,
    /// Known only to what the menu was opened on, which has it done by its number.
    Own(usize),
    /// Shows the card of someone in the open group.
    ShowProfile(ContactId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Archive,
    ArchiveRestore,
    ArrowDown,
    ArrowUp,
    Ban,
    Bell,
    BellOff,
    ChartBar,
    Check,
    ChevronsDownUp,
    ChevronsUpDown,
    CircleSlash,
    CircleStop,
    Copy,
    FileCode,
    FileUp,
    FolderInput,
    FolderMinus,
    FolderPlus,
    Forward,
    Hash,
    IdCard,
    Images,
    Info,
    Key,
    Link,
    ListPlus,
    LogOut,
    MessageSquare,
    MessageSquareDot,
    Mic,
    Pencil,
    Pin,
    PinOff,
    Reply,
    RotateCw,
    Rows,
    ShieldCheck,
    ShieldOff,
    Sigma,
    Smile,
    SmilePlus,
    Sticker,
    Timer,
    Trash,
    UserMinus,
    UserPlus,
    X,
}

impl Item {
    pub(crate) fn new(label: impl Into<String>, choice: Choice) -> Self {
        Self {
            label: label.into(),
            icon: None,
            hint: None,
            checked: None,
            danger: false,
            disabled: false,
            choice,
        }
    }

    fn act(label: impl Into<String>, action: Action) -> Self {
        Self::new(label, Choice::Act(action))
    }

    pub(crate) fn open(label: &str, modal: Modal) -> Self {
        Self::act(label, Action::Open(modal))
    }

    pub(crate) fn icon(mut self, icon: Glyph) -> Self {
        self.icon = Some(icon);
        self
    }

    fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub(crate) fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl From<Item> for Entry {
    fn from(item: Item) -> Self {
        Self::Item(item)
    }
}

fn submenu(label: &'static str, icon: Glyph, entries: Vec<Entry>) -> Submenu {
    Submenu {
        label,
        icon,
        disabled: false,
        entries,
    }
}

/// For a picture in the gallery: what a press on it does, and then the way to its message.
pub fn shared_menu(press: String) -> Vec<Entry> {
    let there = Item::new("Go to message", Choice::Own(1)).icon(Glyph::MessageSquare);
    vec![Item::new(press, Choice::Own(0)).into(), there.into()]
}

/// Everything that goes with a message and isn't its text.
/// A voice note takes the place of anything else, so there must be nothing.
pub fn composer_menu(app: &Snowdrop, chat: &ConversationId, is_empty: bool) -> Vec<Entry> {
    let upload = Item::new("Upload a file", Choice::PickFiles).icon(Glyph::FileUp);
    let conversations = app.stores.conversations.get();
    let kind = conversations.get(chat).map(|chat| chat.kind);
    // In groups only, as in Signal's own app.
    let has_polls = kind == Some(ConversationKind::Group) && app.app().can(Feature::Polls);
    let poll = Item::new("Poll", Choice::WritePoll).icon(Glyph::ChartBar);
    let voice = Item {
        hint: app.shortcut(core_ids::RECORD_VOICE_NOTE),
        ..Item::new("Voice message", Choice::RecordVoice).icon(Glyph::Mic)
    };
    std::iter::once(upload)
        .chain(has_polls.then_some(poll))
        .chain(is_empty.then_some(voice))
        .map(Entry::from)
        .collect()
}

/// Empty for a chat that is not known (any more).
pub fn chat_menu(app: &Snowdrop, chat: &ConversationId) -> Vec<Entry> {
    let conversations = app.stores.conversations.get();
    let Some(conversation) = conversations.get(chat) else {
        return Vec::new();
    };
    let local = Organisation::of(app.stores.local.get().conversation(chat));
    let unread = conversations.unread(chat);
    let read = if unread.count > 0 || unread.mentions > 0 || local.marked_unread {
        Item::act("Mark as read", Action::MarkRead(chat.clone())).icon(Glyph::Check)
    } else {
        Item::act("Mark as unread", Action::MarkUnread(chat.clone())).icon(Glyph::MessageSquareDot)
    };
    let mute = if is_muted(local.muted, app.app().runtime.now()) {
        Item::act("Unmute", Action::Unmute(chat.clone()))
            .icon(Glyph::Bell)
            .into()
    } else {
        let times = MUTES
            .map(|(label, time)| Entry::from(Item::act(label, Action::Mute(chat.clone(), time))));
        Entry::Submenu(submenu("Mute", Glyph::BellOff, times.into()))
    };
    let pin = if local.pinned {
        Item::act("Unpin", Action::Unpin(chat.clone())).icon(Glyph::PinOff)
    } else {
        Item::act("Pin to top", Action::Pin(chat.clone())).icon(Glyph::Pin)
    };
    let archive = if local.archived {
        Item::act("Unarchive", Action::Unarchive(chat.clone())).icon(Glyph::ArchiveRestore)
    } else {
        Item::act("Archive", Action::Archive(chat.clone())).icon(Glyph::Archive)
    };
    let id = Choice::Copy {
        text: chat.to_string(),
        what: "conversation ID",
    };
    let spaces = app.spaces.get();

    let mut entries = vec![read.into(), Entry::Separator, mute, pin.into()];
    entries.push(Entry::Submenu(move_to_space(spaces.data(), chat)));
    entries.extend(move_to_category(spaces.data(), chat).map(Entry::Submenu));
    entries.extend(timer(app, conversation).map(Entry::Submenu));
    entries.extend([
        Entry::Separator,
        Item::new("Copy ID", id).icon(Glyph::Copy).into(),
        Entry::Separator,
        archive.into(),
    ]);
    entries.extend(block(app, chat).map(Entry::from));
    entries
}

fn move_to_space(spaces: &SpacesData, chat: &ConversationId) -> Submenu {
    let current = spaces.space_of(chat).map(|space| &space.id);
    let mut entries: Vec<Entry> = spaces
        .ordered_ids()
        .filter_map(|id| spaces.get(id))
        .map(|space| {
            let here = Some(&space.id) == current;
            let label = match &space.emoji {
                Some(emoji) => format!("{emoji}  {}", space.name),
                None => space.name.clone(),
            };
            let action = if here {
                Action::Unfile(chat.clone())
            } else {
                Action::File(chat.clone(), space.id.clone())
            };
            Item::act(label, action).checked(here).into()
        })
        .collect();
    if !entries.is_empty() {
        entries.push(Entry::Separator);
    }
    if current.is_some() {
        entries.push(Item::act("Remove from space", Action::Unfile(chat.clone())).into());
    }
    let chats = vec![chat.clone()];
    entries.push(Item::open("New space…", Modal::CreateSpace { chats }).into());
    submenu("Move to space", Glyph::FolderInput, entries)
}

/// For whoever does not drag rows from category to category.
fn move_to_category(spaces: &SpacesData, chat: &ConversationId) -> Option<Submenu> {
    let space = spaces.space_of(chat).filter(|s| s.categories.len() > 1)?;
    let here = space.categories.iter().find(|c| c.chats.contains(chat));
    let entries = space.categories.iter().map(|category| {
        let to = Action::MoveToCategory(chat.clone(), category.id.clone());
        let is_here = here.is_some_and(|here| here.id == category.id);
        let item = Item::act(&category.name, to).checked(is_here);
        item.into()
    });
    let entries = entries.collect();
    Some(submenu("Move to category", Glyph::Rows, entries))
}

/// In a group the timer is among its details: only who may change those sees the choice.
fn timer(app: &Snowdrop, chat: &Conversation) -> Option<Submenu> {
    let session = app.stores.session.get();
    let may =
        chat.kind == ConversationKind::Direct || can_edit_group_info(Some(chat), session.self_id());
    if !may || !app.app().can(Feature::ConversationSettings) {
        return None;
    }
    let entries = TIMERS.map(|(label, seconds)| {
        let set = Action::SetTimer(chat.id.clone(), seconds);
        let item = Item::act(label, set).checked(chat.expire_timer_sec == seconds);
        item.into()
    });
    Some(Submenu {
        // It would be a message to everyone there.
        disabled: app.send.change_refusal(&chat.id).is_some(),
        ..submenu("Disappearing messages", Glyph::Timer, entries.into())
    })
}

/// Blocks a person or a group, or lets them in again; a dialog asks first. Not for the user, nor
/// for somebody who is not known.
pub fn block(app: &Snowdrop, chat: &ConversationId) -> Option<Item> {
    if !app.requests.can_block() {
        return None;
    }
    let conversations = app.stores.conversations.get();
    let conversation = conversations.get(chat);
    let (kind, id) = chat.parts()?;
    let (blocked, noun) = match kind {
        ConversationKind::Direct => {
            let id = ContactId::from(id);
            let contacts = app.stores.contacts.get();
            let contact = contacts.get(&id);
            if contact.is_none() && conversation.is_none() {
                return None;
            }
            let session = app.stores.session.get();
            if contact.is_some_and(|c| c.is_self) || session.self_id() == Some(&id) {
                return None;
            }
            (contact.is_some_and(|c| c.blocked), "")
        }
        ConversationKind::Group => (conversation?.blocked, " group"),
    };
    let ask = Modal::Block {
        chat: chat.clone(),
        unblock: blocked,
    };
    Some(if blocked {
        Item::open(&format!("Unblock{noun}"), ask).icon(Glyph::CircleSlash)
    } else {
        Item::open(&format!("Block{noun}"), ask)
            .icon(Glyph::Ban)
            .danger()
    })
}

pub fn space_menu(app: &Snowdrop, id: &SpaceId) -> Vec<Entry> {
    let spaces = app.spaces.get();
    let spaces = spaces.data();
    let Some(space) = spaces.get(id) else {
        return Vec::new();
    };
    let new_category = Modal::Category {
        space: id.clone(),
        category: None,
    };
    let mut entries = vec![
        mark_all_read(app, vec![id.clone()]).into(),
        Entry::Separator,
        Item::act("Mute space", Action::MuteSpace(id.clone(), !space.muted))
            .icon(Glyph::BellOff)
            .checked(space.muted)
            .into(),
        Item::open("Edit space", Modal::EditSpace(id.clone()))
            .icon(Glyph::Pencil)
            .into(),
        Item::open("Create category", new_category)
            .icon(Glyph::ListPlus)
            .into(),
    ];
    let own = |entry: &RailEntry| matches!(entry, RailEntry::Space(space) if space == id);
    if let Some(at) = spaces.rail().iter().position(own) {
        entries.push(Entry::Separator);
        let [up, down] = up_and_down(at, spaces.rail().len(), |to| Action::MoveOnRail(at, to));
        entries.extend([up.into(), down.into()]);
    }
    entries.extend(folders(spaces, space));
    entries.extend([
        Entry::Separator,
        Item::open("Delete space", Modal::DeleteSpace(id.clone()))
            .icon(Glyph::Trash)
            .danger()
            .into(),
    ]);
    entries
}

/// To join a folder, start one with another space, or leave the one it is in.
fn folders(spaces: &SpacesData, space: &Space) -> impl Iterator<Item = Entry> {
    let together = |with: &SpaceId| Action::PutTogether {
        space: space.id.clone(),
        with: with.clone(),
    };
    let mut own = false;
    let (mut join, mut start) = (Vec::new(), Vec::new());
    for entry in spaces.rail() {
        match entry {
            RailEntry::Folder(folder) if folder.spaces.contains(&space.id) => own = true,
            RailEntry::Folder(folder) => {
                if let Some(first) = folder.spaces.first() {
                    join.push(Item::act(&folder.name, together(first)).into());
                }
            }
            RailEntry::Space(id) if *id == space.id => {}
            RailEntry::Space(id) => {
                if let Some(other) = spaces.get(id) {
                    let label = format!("New folder with {}", other.name);
                    start.push(Item::act(label, together(id)).into());
                }
            }
        }
    }
    join.append(&mut start);
    let add = submenu("Add to folder", Glyph::FolderPlus, join);
    let add = (!add.entries.is_empty()).then_some(Entry::Submenu(add));
    let leave = Item::act("Remove from folder", Action::LeaveFolder(space.id.clone()));
    let leave = own.then(|| leave.icon(Glyph::FolderMinus).into());
    add.into_iter().chain(leave)
}

pub fn folder_menu(app: &Snowdrop, id: &FolderId) -> Vec<Entry> {
    let spaces = app.spaces.get();
    let folder = spaces.data().rail().iter().find_map(|entry| match entry {
        RailEntry::Folder(folder) if folder.id == *id => Some(folder),
        _ => None,
    });
    let Some(folder) = folder else {
        return Vec::new();
    };
    let (label, icon) = if folder.collapsed {
        ("Expand folder", Glyph::ChevronsUpDown)
    } else {
        ("Collapse folder", Glyph::ChevronsDownUp)
    };
    vec![
        mark_all_read(app, folder.spaces.clone()).into(),
        Item::act(label, Action::ToggleFolder(id.clone()))
            .icon(icon)
            .into(),
        Entry::Separator,
        Item::open("Rename and recolour…", Modal::EditFolder(id.clone()))
            .icon(Glyph::Pencil)
            .into(),
        Item::act("Dissolve folder", Action::DissolveFolder(id.clone()))
            .icon(Glyph::FolderMinus)
            .into(),
    ]
}

pub fn category_menu(app: &Snowdrop, space: &SpaceId, id: &CategoryId) -> Vec<Entry> {
    let spaces = app.spaces.get();
    let categories = spaces
        .data()
        .get(space)
        .map_or(&[][..], |s| s.categories.as_slice());
    let Some(at) = categories.iter().position(|category| category.id == *id) else {
        return Vec::new();
    };
    let open = |category| Modal::Category {
        space: space.clone(),
        category,
    };
    let [up, down] = up_and_down(at, categories.len(), |to| {
        Action::MoveCategory(space.clone(), id.clone(), to)
    });
    vec![
        Item::open("Rename category", open(Some(id.clone())))
            .icon(Glyph::Pencil)
            .into(),
        Item::open("Create category", open(None))
            .icon(Glyph::ListPlus)
            .into(),
        Entry::Separator,
        up.into(),
        down.into(),
        Entry::Separator,
        Item::act(
            "Delete category",
            Action::RemoveCategory(space.clone(), id.clone()),
        )
        .icon(Glyph::Trash)
        .danger()
        .disabled(categories.len() <= 1)
        .into(),
    ]
}

pub fn account_menu(app: &Snowdrop) -> Vec<Entry> {
    let label = sign_out_label(app.app().backend.kind());
    let item = Item::open(label, Modal::SignOut);
    vec![item.icon(Glyph::LogOut).danger().into()]
}

/// Offered while a chat that is not archived has something unread. It reads the archived too.
fn mark_all_read(app: &Snowdrop, spaces: Vec<SpaceId>) -> Item {
    let nothing = spaces
        .iter()
        .all(|space| app.unread_in(space, false).is_empty());
    Item::act("Mark all as read", Action::MarkSpacesRead(spaces))
        .icon(Glyph::Check)
        .disabled(nothing)
}

/// One place up and one down, for what is at `at` of `count`.
fn up_and_down(at: usize, count: usize, to: impl Fn(usize) -> Action) -> [Item; 2] {
    [
        Item::act("Move up", to(at.saturating_sub(1)))
            .icon(Glyph::ArrowUp)
            .disabled(at == 0),
        Item::act("Move down", to(at + 1))
            .icon(Glyph::ArrowDown)
            .disabled(at + 1 == count),
    ]
}
