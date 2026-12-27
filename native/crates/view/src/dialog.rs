//! The dialogs about spaces, folders and categories, and the ones that only ask. Each is a value
//! that the window draws and changes as the user does, until they are done.

pub mod group;
mod message;
mod poll;
pub mod safety;
mod sticker;

use std::cmp::Reverse;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use indexmap::IndexSet;
use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_app::arrange::SpaceDraft;
use snowdrop_core::stores::spaces::{CategoryId, FolderId, Hue, RailEntry, Space, SpaceId};
use snowdrop_core::stores::ui::Modal;
use snowdrop_core::stores::views::{Row, conversation_rows};
use snowdrop_domain::color::initials_for;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::fuzzy::fuzzy_filter;
use snowdrop_domain::groups::must_choose_new_admin;
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::text::{strip_bidi_controls, trim};
use snowdrop_domain::{ContactId, ConversationId};

use crate::face::Face;
use crate::look::Look;
use crate::overview::Overview;

pub use message::{Details, Person};
pub use poll::{PollVotes, Votes};
pub use sticker::{Pack, PackDialog, PackView};

/// How many characters a name can have.
pub const LONGEST_NAME: usize = 40;

/// What a space can have for a picture. The first is its initials.
pub const EMOJI: [&str; 12] = [
    "", "🎯", "🏡", "🧗", "🎮", "🎧", "📚", "🌱", "⚽", "🍳", "✈️", "💼",
];

/// How many chats are suggested at most.
const SUGGESTED: usize = 5;

fn is_name(name: &str) -> bool {
    !trim(name).is_empty()
}

/// Makes a space, or changes one.
#[derive(Clone)]
pub struct SpaceDialog {
    /// The space it changes, and the chats that were in it when the dialog opened.
    edits: Option<(SpaceId, IndexSet<ConversationId>)>,
    pub draft: SpaceDraft,
}

impl fmt::Debug for SpaceDialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpaceDialog").finish_non_exhaustive()
    }
}

impl SpaceDialog {
    pub fn create(app: &Snowdrop, chats: &[ConversationId]) -> Self {
        let slot = app.spaces.get().data().all().count() % 12 + 1;
        #[allow(clippy::cast_precision_loss, reason = "a slot from 1 to 12")]
        let hue = Hue::new(slot as f64);
        Self {
            edits: None,
            draft: SpaceDraft {
                name: String::new(),
                emoji: String::new(),
                hue,
                chats: chats.iter().cloned().collect(),
            },
        }
    }

    pub fn edit(app: &Snowdrop, id: &SpaceId) -> Option<Self> {
        let spaces = app.spaces.get();
        let space = spaces.data().get(id)?;
        let chats: IndexSet<_> = chats_of(space).cloned().collect();
        Some(Self {
            edits: Some((id.clone(), chats.clone())),
            draft: SpaceDraft {
                name: space.name.clone(),
                emoji: space.emoji.clone().unwrap_or_default(),
                hue: space.hue,
                chats,
            },
        })
    }

    pub fn title(&self) -> &'static str {
        match self.edits {
            None => "Create a space",
            Some(_) => "Edit space",
        }
    }

    pub fn description(&self) -> Option<&'static str> {
        self.edits.is_none().then_some(
            "Spaces gather related Signal groups in one place. They live on this device only; \
             nobody else sees them.",
        )
    }

    pub fn confirm(&self) -> String {
        match (&self.edits, self.draft.chats.len()) {
            (Some(_), _) => "Save".to_owned(),
            (None, 0) => "Create space".to_owned(),
            (None, picked) => format!("Create with {picked}"),
        }
    }

    pub fn is_ready(&self) -> bool {
        is_name(&self.draft.name)
    }

    /// What stands for the space on the rail.
    pub fn face(&self) -> String {
        match (self.draft.emoji.as_str(), self.draft.name.as_str()) {
            ("", "") => initials_for("New space"),
            ("", name) => initials_for(name),
            (emoji, _) => emoji.to_owned(),
        }
    }

    pub fn pick(&mut self, chat: &ConversationId, on: bool) {
        if on {
            self.draft.chats.insert(chat.clone());
        } else {
            self.draft.chats.shift_remove(chat);
        }
    }

    pub fn save(&self, app: &Snowdrop) {
        if !self.is_ready() {
            return;
        }
        match &self.edits {
            None => app.create_space(&self.draft),
            Some((id, before)) => app.edit_space(id, before, &self.draft),
        }
    }

    pub fn checklist(&self, overview: &Overview, query: &str) -> Checklist {
        let edits = self.edits.as_ref().map(|(id, _)| id);
        overview.look(|look, order| {
            let picked = &self.draft.chats;
            let mut rows =
                conversation_rows(&look.conversations, look.local.conversations(), order);
            rows.retain(|row| !row.local.archived);
            // Spaces are mostly for groups.
            rows.sort_by_key(|row| row.conversation.kind == ConversationKind::Direct);
            let list = List {
                look,
                edits,
                picked,
            };
            let title = |chat: &ConversationId| Some(look.conversations.get(chat)?.title.clone());
            let chips = picked.iter().filter_map(|c| Some((c.clone(), title(c)?)));
            let searches = !trim(query).is_empty();
            let choice = |row: &Row| list.choice(&row.conversation.id, 0);
            Checklist {
                picked: chips.collect(),
                because: if picked.is_empty() {
                    "Recent groups"
                } else {
                    "Shares people with your picks"
                },
                suggested: if searches {
                    Vec::new()
                } else {
                    let suggested = list.suggested(&rows).into_iter();
                    suggested
                        .filter_map(|(row, shared)| list.choice(&row.conversation.id, shared))
                        .collect()
                },
                all: if searches {
                    let found = fuzzy_filter(query, &rows, |row| &row.conversation.title);
                    found.iter().filter_map(|(row, _)| choice(row)).collect()
                } else {
                    rows.iter().filter_map(choice).collect()
                },
            }
        })
    }
}

fn chats_of(space: &Space) -> impl Iterator<Item = &ConversationId> {
    space.categories.iter().flat_map(|c| &c.chats)
}

/// The chats a space can have.
#[derive(Clone, PartialEq, Eq)]
pub struct Checklist {
    /// Those that were picked, with their titles.
    pub picked: Vec<(ConversationId, String)>,
    /// None while the user searches.
    pub suggested: Vec<Choice>,
    /// Why those are suggested.
    pub because: &'static str,
    pub all: Vec<Choice>,
}

impl Checklist {
    /// Said when `all` is empty.
    pub fn nothing(query: &str) -> String {
        format!("Nothing matches “{query}”.")
    }
}

impl fmt::Debug for Checklist {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Checklist").finish_non_exhaustive()
    }
}

/// A chat to pick.
#[derive(Clone, PartialEq, Eq)]
pub struct Choice {
    pub chat: ConversationId,
    pub title: String,
    /// What it is and where it is now.
    pub about: String,
    pub face: Face,
    pub picked: bool,
}

impl fmt::Debug for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Choice").finish_non_exhaustive()
    }
}

struct List<'a> {
    look: &'a Look<'a>,
    edits: Option<&'a SpaceId>,
    picked: &'a IndexSet<ConversationId>,
}

impl List<'_> {
    /// The space a chat is in, if that is not the one the dialog is about.
    fn elsewhere(&self, chat: &ConversationId) -> Option<&Space> {
        let space = self.look.spaces.space_of(chat)?;
        (Some(&space.id) != self.edits).then_some(space)
    }

    fn choice(&self, id: &ConversationId, shared: usize) -> Option<Choice> {
        let chat = self.look.conversations.get(id)?;
        let kind = match (chat.kind, chat.member_ids.len()) {
            (ConversationKind::Direct, _) => "Direct message".to_owned(),
            (ConversationKind::Group, 1) => "1 member".to_owned(),
            (ConversationKind::Group, members) => format!("{members} members"),
        };
        let about = [
            (shared > 0).then(|| format!("{shared} in common")),
            Some(kind),
            self.elsewhere(id)
                .map(|space| format!("moves from {}", space.name)),
        ];
        Some(Choice {
            chat: id.clone(),
            title: chat.title.clone(),
            about: about.into_iter().flatten().collect::<Vec<_>>().join(" · "),
            face: Face::of_chat(self.look, chat),
            picked: self.picked.contains(id),
        })
    }

    /// The chats that share the most people with those picked, and how many. With nobody to go by
    /// the latest groups that are in no other space.
    fn suggested<'r>(&self, rows: &'r [Row]) -> Vec<(&'r Row, usize)> {
        let me = self.look.session.self_id();
        let others = |row: &'r Row| {
            let members = row.conversation.member_ids.iter();
            members.filter(move |member| Some(*member) != me)
        };
        let (picked, open): (Vec<_>, Vec<_>) = rows
            .iter()
            .partition(|row| self.picked.contains(&row.conversation.id));
        let people: HashSet<&ContactId> = picked.into_iter().flat_map(others).collect();
        let recent = |row: &Row| Reverse(row.conversation.last_activity_at);
        let is_free = |row: &Row| self.elsewhere(&row.conversation.id).is_none();
        let is_group = |row: &Row| row.conversation.kind == ConversationKind::Group;
        let mut found: Vec<(&Row, usize)> = if people.is_empty() {
            let groups = open.into_iter().filter(|r| is_group(r) && is_free(r));
            groups.map(|row| (row, 0)).collect()
        } else {
            let shared = |row| others(row).filter(|who| people.contains(who)).count();
            let rows = open.into_iter().map(|row| (row, shared(row)));
            rows.filter(|(_, shared)| *shared > 0).collect()
        };
        found.sort_by_key(|(row, shared)| {
            (Reverse(*shared), !is_group(row), !is_free(row), recent(row))
        });
        found.truncate(SUGGESTED);
        found
    }
}

/// Changes the name and the colour of a folder.
#[derive(Clone)]
pub struct FolderDialog {
    id: FolderId,
    pub name: String,
    pub hue: Option<Hue>,
}

impl fmt::Debug for FolderDialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FolderDialog").finish_non_exhaustive()
    }
}

impl FolderDialog {
    pub fn new(app: &Snowdrop, id: &FolderId) -> Option<Self> {
        let spaces = app.spaces.get();
        spaces.data().rail().iter().find_map(|entry| match entry {
            RailEntry::Folder(folder) if folder.id == *id => Some(Self {
                id: id.clone(),
                name: folder.name.clone(),
                hue: folder.hue,
            }),
            _ => None,
        })
    }

    pub fn is_ready(&self) -> bool {
        is_name(&self.name)
    }

    pub fn save(&self, app: &Snowdrop) {
        if self.is_ready() {
            app.edit_folder(&self.id, &self.name, self.hue);
        }
    }
}

/// Makes a category in a space, or renames one.
#[derive(Clone)]
pub struct CategoryDialog {
    space: SpaceId,
    category: Option<CategoryId>,
    pub name: String,
}

impl fmt::Debug for CategoryDialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CategoryDialog").finish_non_exhaustive()
    }
}

impl CategoryDialog {
    pub fn new(app: &Snowdrop, space: &SpaceId, category: Option<&CategoryId>) -> Self {
        let spaces = app.spaces.get();
        let there = spaces.data().get(space).and_then(|space| {
            let mut categories = space.categories.iter();
            categories.find(|c| Some(&c.id) == category)
        });
        Self {
            space: space.clone(),
            category: category.cloned(),
            name: there.map(|c| c.name.clone()).unwrap_or_default(),
        }
    }

    pub fn title(&self) -> &'static str {
        match self.category {
            None => "Create category",
            Some(_) => "Rename category",
        }
    }

    pub fn description(&self) -> Option<&'static str> {
        self.category
            .is_none()
            .then_some("Categories group conversations inside a space. Drag rows between them.")
    }

    pub fn confirm(&self) -> &'static str {
        match self.category {
            None => "Create category",
            Some(_) => "Save",
        }
    }

    pub fn is_ready(&self) -> bool {
        is_name(&self.name)
    }

    pub fn save(&self, app: &Snowdrop) {
        if self.is_ready() {
            app.save_category(&self.space, self.category.as_ref(), &self.name);
        }
    }
}

/// Asks before something is done.
#[derive(Clone, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "none of them follows from the others"
)]
pub struct Question {
    pub title: String,
    pub body: String,
    pub confirm: &'static str,
    /// In place of `confirm` while it is being done.
    pub busy: &'static str,
    /// It takes something away.
    pub danger: bool,
    /// Cancel has the focus, so that Enter cannot do it by accident.
    pub careful: bool,
    /// It cannot be done now; `body` says why.
    pub refused: bool,
    /// The message it is about.
    pub about: Option<About>,
    /// Someone has to be picked first who takes the user's place.
    pub needs_admin: bool,
}

/// What is shown of the message a question is about.
#[derive(Clone, PartialEq, Eq)]
pub struct About {
    pub author: Option<String>,
    pub text: String,
    /// The question is not asked while Ctrl and Shift are held, and says so.
    pub can_skip: bool,
}

impl fmt::Debug for About {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("About").finish_non_exhaustive()
    }
}

impl fmt::Debug for Question {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Question").finish_non_exhaustive()
    }
}

impl Question {
    /// What `modal` asks, unless it is no question or what it is about is gone.
    pub fn of(app: &Snowdrop, modal: &Modal) -> Option<Self> {
        match modal {
            Modal::DeleteSpace(space) => Self::delete_space(app, space),
            Modal::Block { chat, unblock } => Self::block(app, chat, *unblock),
            Modal::DeleteRequest { chat } => Self::delete_request(app, chat),
            Modal::Message {
                chat,
                message,
                dialog,
            } => Self::of_message(app, chat, message, dialog),
            Modal::Group { chat, dialog } => group::of_group(app, chat, dialog),
            _ => None,
        }
    }

    fn delete_space(app: &Snowdrop, id: &SpaceId) -> Option<Self> {
        let spaces = app.spaces.get();
        let space = spaces.data().get(id)?;
        let count = chats_of(space).count();
        let s = if count == 1 { "" } else { "s" };
        Some(Self {
            title: format!("Delete “{}”?", space.name),
            body: if count > 0 {
                format!(
                    "Its {count} conversation{s} move back to Home. No messages are deleted and \
                     nobody else is affected."
                )
            } else {
                "The space is empty. Nobody else is affected.".to_owned()
            },
            confirm: "Delete space",
            busy: "Working…",
            danger: true,
            careful: true,
            refused: false,
            about: None,
            needs_admin: false,
        })
    }

    /// In Signal Desktop's words. Blocking a group leaves it too, so its only admin has to find
    /// another first.
    fn delete_request(app: &Snowdrop, chat: &ConversationId) -> Option<Self> {
        let conversations = app.stores.conversations.get();
        let is_group = conversations.get(chat)?.kind == ConversationKind::Group;
        let (title, body, confirm) = if is_group {
            let body = "You'll leave the group and its messages will be deleted from this device.";
            ("Delete and leave?", body, "Delete and leave")
        } else {
            let body = "Its messages will be deleted from this device. They are not told.";
            ("Delete this chat?", body, "Delete")
        };
        Some(Self {
            title: title.to_owned(),
            body: body.to_owned(),
            confirm,
            busy: confirm,
            danger: true,
            careful: false,
            refused: false,
            about: None,
            needs_admin: false,
        })
    }

    fn block(app: &Snowdrop, chat: &ConversationId, unblock: bool) -> Option<Self> {
        let conversations = app.stores.conversations.get();
        let conversation = conversations.get(chat);
        let (kind, id) = chat.parts()?;
        let contacts = app.stores.contacts.get();
        let name = match kind {
            ConversationKind::Direct => {
                let contact: Option<&Contact> =
                    contacts.get(&ContactId::from(id)).map(AsRef::as_ref);
                let title = conversation.map(|c| &c.title);
                contact.map(|c| &c.name).or(title)?
            }
            ConversationKind::Group => &conversation?.title,
        };
        let name = strip_bidi_controls(name);
        let is_group = kind == ConversationKind::Group;
        let refused = !unblock && is_group && {
            let session = app.stores.session.get();
            must_choose_new_admin(conversation.map(AsRef::as_ref), session.self_id())
        };
        let (title, body) = match (unblock, is_group) {
            (true, true) => (
                format!("Unblock {name}?"),
                "Group members will be able to add you to this group again.",
            ),
            (true, false) => (
                format!("Unblock {name}?"),
                "You will be able to message and call each other.",
            ),
            (false, true) => (
                format!("Block and Leave {name}?"),
                "You will no longer receive messages or updates from this group and members won't \
                 be able to add you to this group again.",
            ),
            (false, false) => (
                format!("Block {name}?"),
                "Blocked people won't be able to call you or send you messages.",
            ),
        };
        Some(Self {
            title,
            body: if refused {
                "You are the only admin of this group. Leave it first and choose a new admin, then \
                 you can block it."
            } else {
                body
            }
            .to_owned(),
            confirm: if unblock { "Unblock" } else { "Block" },
            busy: if unblock {
                "Unblocking…"
            } else {
                "Blocking…"
            },
            danger: !unblock,
            careful: !unblock,
            refused,
            about: None,
            needs_admin: false,
        })
    }
}

/// Does what a question asked for. The answer says why it could not be done. `admins` are those
/// who were picked to take the user's place.
pub async fn answer(app: Rc<Snowdrop>, modal: Modal, admins: Vec<ContactId>) -> Result<(), String> {
    let (chat, unblock) = match modal {
        Modal::DeleteSpace(space) => {
            app.delete_space(&space);
            return Ok(());
        }
        Modal::Block { chat, unblock } => (chat, unblock),
        Modal::DeleteRequest { chat } => {
            let done = app.requests.remove(&chat).await;
            let failed = "Couldn't delete this request. Try again.";
            return done.then_some(()).ok_or_else(|| failed.to_owned());
        }
        Modal::Message {
            chat,
            message,
            dialog,
        } => {
            if let Some(what) = message::answered(&dialog) {
                app.act(Action::Message(chat, message, what));
            }
            return Ok(());
        }
        Modal::Group { chat, dialog } => {
            return group::answer(&app, &chat, dialog, admins).await;
        }
        _ => return Ok(()),
    };
    let (verb, done) = if unblock {
        ("unblock", app.requests.unblock(&chat).await)
    } else {
        ("block", app.requests.block(&chat).await)
    };
    if done {
        return Ok(());
    }
    let whom = match chat.parts() {
        Some((ConversationKind::Group, _)) => "this group",
        _ => "them",
    };
    Err(format!(
        "Couldn't {verb} {whom}. Check the connection and try again."
    ))
}
