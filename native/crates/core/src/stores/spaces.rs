//! Spaces: the user's own grouping of chats into community-like collections with categories.
//! Signal has no such thing; this is kept on this device only. A chat is in at most one space;
//! a direct chat still shows in Home as well.

use std::collections::{HashSet, VecDeque};
use std::fmt;

use indexmap::IndexMap;
use serde::Deserialize;
use serde::de::IntoDeserializer;
use serde::de::value::Error as ValueError;
use snowdrop_domain::text::trim;
use snowdrop_domain::{ConversationId, ConversationKind};

use crate::records::{Json, Schema};

macro_rules! id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl From<&str> for $name {
            fn from(id: &str) -> Self {
                Self(id.to_owned())
            }
        }

        impl From<String> for $name {
            fn from(id: String) -> Self {
                Self(id)
            }
        }
    };
}

id!(SpaceId);
id!(CategoryId);
id!(FolderId);

pub const DEFAULT_CATEGORY_NAME: &str = "Chats";
/// In UTF-16 units.
const FOLDER_NAME_MAX: usize = 40;

/// Without the names, which the user chose.
macro_rules! quiet_debug {
    ($($name:ident),*) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )*};
}

quiet_debug!(Category, Space, Folder, RailEntry);

/// An avatar colour slot, 1 to 12.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hue(u8);

impl Hue {
    /// Anything that is not a slot is the first.
    pub fn new(value: f64) -> Self {
        let slot = (1..=12u8).find(|slot| f64::from(*slot).total_cmp(&value).is_eq());
        Self(slot.unwrap_or(1))
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Category {
    pub id: CategoryId,
    pub name: String,
    pub collapsed: bool,
    /// May name chats not known (yet): they are hidden, never dropped.
    pub chats: Vec<ConversationId>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Space {
    pub id: SpaceId,
    pub name: String,
    pub emoji: Option<String>,
    pub hue: Hue,
    pub muted: bool,
    /// Never empty.
    pub categories: Vec<Category>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Folder {
    pub id: FolderId,
    pub name: String,
    pub collapsed: bool,
    pub spaces: Vec<SpaceId>,
    /// `None` is neutral.
    pub hue: Option<Hue>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum RailEntry {
    Space(SpaceId),
    Folder(Folder),
}

impl RailEntry {
    fn spaces(&self) -> &[SpaceId] {
        match self {
            Self::Space(id) => std::slice::from_ref(id),
            Self::Folder(folder) => &folder.spaces,
        }
    }

    fn folder_mut(&mut self) -> Option<&mut Folder> {
        match self {
            Self::Folder(folder) => Some(folder),
            Self::Space(_) => None,
        }
    }
}

/// One thing on the rail, as a drag names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RailRef {
    Space(SpaceId),
    Folder(FolderId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum HomeSection {
    /// The one list of direct chats and groups.
    Conversations,
    /// The two lists when Home is split by type.
    Direct,
    Groups,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HomeCollapsed {
    pub conversations: bool,
    pub direct: bool,
    pub groups: bool,
}

/// The persisted part.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SpacesData {
    spaces: IndexMap<SpaceId, Space>,
    rail: Vec<RailEntry>,
    home_collapsed: HomeCollapsed,
    /// The default spaces were made once: they never come back after being deleted.
    seeded: bool,
}

#[derive(Debug, Default)]
pub struct SpaceInput<'a> {
    pub name: &'a str,
    pub emoji: Option<&'a str>,
    pub hue: Option<f64>,
    pub chats: &'a [ConversationId],
}

#[derive(Debug, Default)]
pub struct SpacePatch<'a> {
    /// A blank name leaves it as it is.
    pub name: Option<&'a str>,
    /// An empty emoji clears it.
    pub emoji: Option<&'a str>,
    pub hue: Option<f64>,
    pub muted: Option<bool>,
}

#[derive(Debug)]
pub struct SpaceSeed {
    pub name: String,
    pub emoji: Option<String>,
    pub categories: Vec<(String, Vec<ConversationId>)>,
}

/// What a fresh id is for; it is the id's prefix.
pub type NewId = Box<dyn FnMut(&'static str) -> String>;

pub struct Spaces {
    data: SpacesData,
    new_id: NewId,
}

impl fmt::Debug for SpacesData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpacesData").finish_non_exhaustive()
    }
}

impl fmt::Debug for Spaces {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Spaces").finish_non_exhaustive()
    }
}

impl SpacesData {
    pub fn get(&self, id: &SpaceId) -> Option<&Space> {
        self.spaces.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &Space> {
        self.spaces.values()
    }

    pub fn rail(&self) -> &[RailEntry] {
        &self.rail
    }

    pub fn home_collapsed(&self) -> HomeCollapsed {
        self.home_collapsed
    }

    /// The spaces in rail order, folders flattened.
    pub fn ordered_ids(&self) -> impl Iterator<Item = &SpaceId> {
        self.rail.iter().flat_map(RailEntry::spaces)
    }

    pub fn space_of(&self, chat: &ConversationId) -> Option<&Space> {
        self.spaces
            .values()
            .rfind(|s| s.categories.iter().any(|c| c.chats.contains(chat)))
    }

    /// A chat's own mute is folded with this wherever it shows.
    pub fn in_muted_space(&self, chat: &ConversationId) -> bool {
        self.space_of(chat).is_some_and(|s| s.muted)
    }

    /// Home shows every direct chat, and the groups filed nowhere.
    pub fn is_in_home(&self, chat: &ConversationId, kind: ConversationKind) -> bool {
        kind == ConversationKind::Direct || self.space_of(chat).is_none()
    }

    /// Folds `incoming` into `existing`, what a scope already had: it wins a conflict, and
    /// whatever only `incoming` has is added.
    pub fn merge(existing: &Self, incoming: &Self) -> Self {
        let mut used: HashSet<SpaceId> = existing.ordered_ids().cloned().collect();
        let mut rail = existing.rail.clone();
        for entry in &incoming.rail {
            match entry {
                RailEntry::Space(id) => {
                    if used.insert(id.clone()) {
                        rail.push(entry.clone());
                    }
                }
                RailEntry::Folder(folder) => {
                    let spaces: Vec<SpaceId> = folder
                        .spaces
                        .iter()
                        .filter(|id| !used.contains(*id))
                        .cloned()
                        .collect();
                    used.extend(spaces.iter().cloned());
                    rail.extend(folder_of(folder, spaces));
                }
            }
        }
        // A chat sits in one space: where the scope had it wins.
        let held: HashSet<&ConversationId> = existing
            .spaces
            .values()
            .flat_map(|s| &s.categories)
            .flat_map(|c| &c.chats)
            .collect();
        let mut spaces = incoming.spaces.clone();
        for category in spaces.values_mut().flat_map(|s| &mut s.categories) {
            category.chats.retain(|chat| !held.contains(chat));
        }
        spaces.extend(existing.spaces.iter().map(|(k, v)| (k.clone(), v.clone())));
        let (a, b) = (existing.home_collapsed, incoming.home_collapsed);
        Self {
            spaces,
            rail,
            home_collapsed: HomeCollapsed {
                conversations: a.conversations || b.conversations,
                direct: a.direct || b.direct,
                groups: a.groups || b.groups,
            },
            seeded: existing.seeded || incoming.seeded,
        }
    }
}

/// A folder of one is just a space, and of none is nothing.
fn folder_of(folder: &Folder, spaces: Vec<SpaceId>) -> Option<RailEntry> {
    match <[SpaceId; 1]>::try_from(spaces) {
        Ok([only]) => Some(RailEntry::Space(only)),
        Err(spaces) if spaces.is_empty() => None,
        Err(spaces) => Some(RailEntry::Folder(Folder {
            spaces,
            ..folder.clone()
        })),
    }
}

fn without_space(rail: &[RailEntry], space: &SpaceId) -> Vec<RailEntry> {
    rail.iter()
        .filter_map(|entry| match entry {
            RailEntry::Space(id) => (id != space).then(|| entry.clone()),
            RailEntry::Folder(folder) => {
                let spaces = folder.spaces.iter().filter(|id| *id != space);
                folder_of(folder, spaces.cloned().collect())
            }
        })
        .collect()
}

impl Spaces {
    pub fn new(data: SpacesData, new_id: NewId) -> Self {
        Self { data, new_id }
    }

    pub fn data(&self) -> &SpacesData {
        &self.data
    }

    /// Takes data read anew, when the scope changes.
    pub fn replace(&mut self, data: SpacesData) {
        self.data = data;
    }

    fn take_out(&mut self, chat: &ConversationId) {
        for category in self
            .data
            .spaces
            .values_mut()
            .flat_map(|s| &mut s.categories)
        {
            category.chats.retain(|c| c != chat);
        }
    }

    fn category_mut(&mut self, space: &SpaceId, category: &CategoryId) -> Option<&mut Category> {
        let space = self.data.spaces.get_mut(space)?;
        space.categories.iter_mut().find(|c| c.id == *category)
    }

    fn folder_mut(&mut self, folder: &FolderId) -> Option<&mut Folder> {
        self.data
            .rail
            .iter_mut()
            .filter_map(RailEntry::folder_mut)
            .find(|f| f.id == *folder)
    }

    pub fn create_space(&mut self, input: &SpaceInput<'_>) -> SpaceId {
        let id = SpaceId((self.new_id)("space"));
        let mut chats: Vec<ConversationId> = Vec::new();
        for chat in input.chats {
            if !chats.contains(chat) {
                self.take_out(chat);
                chats.push(chat.clone());
            }
        }
        #[allow(clippy::cast_precision_loss, reason = "a slot from 1 to 12")]
        let next_hue = (self.data.spaces.len() % 12 + 1) as f64;
        let name = trim(input.name);
        let space = Space {
            id: id.clone(),
            name: if name.is_empty() { "New space" } else { name }.to_owned(),
            hue: Hue::new(input.hue.unwrap_or(next_hue)),
            muted: false,
            emoji: input.emoji.filter(|e| !e.is_empty()).map(str::to_owned),
            categories: vec![Category {
                id: CategoryId((self.new_id)("cat")),
                name: DEFAULT_CATEGORY_NAME.to_owned(),
                collapsed: false,
                chats,
            }],
        };
        self.data.spaces.insert(id.clone(), space);
        self.data.rail.push(RailEntry::Space(id.clone()));
        id
    }

    pub fn update_space(&mut self, id: &SpaceId, patch: &SpacePatch<'_>) {
        let Some(space) = self.data.spaces.get_mut(id) else {
            return;
        };
        if let Some(name) = patch.name.map(trim).filter(|n| !n.is_empty()) {
            name.clone_into(&mut space.name);
        }
        if let Some(emoji) = patch.emoji {
            space.emoji = (!emoji.is_empty()).then(|| emoji.to_owned());
        }
        if let Some(hue) = patch.hue {
            space.hue = Hue::new(hue);
        }
        if let Some(muted) = patch.muted {
            space.muted = muted;
        }
    }

    /// Its chats return to Home.
    pub fn delete_space(&mut self, id: &SpaceId) {
        if self.data.spaces.shift_remove(id).is_some() {
            self.data.rail = without_space(&self.data.rail, id);
        }
    }

    /// Moves a chat into a space: at the end of `category`, or of the first one.
    pub fn assign(
        &mut self,
        chat: &ConversationId,
        space: &SpaceId,
        category: Option<&CategoryId>,
    ) {
        if !self.data.spaces.contains_key(space) {
            return;
        }
        self.take_out(chat);
        let Some(space) = self.data.spaces.get_mut(space) else {
            return;
        };
        let at = space
            .categories
            .iter()
            .position(|c| Some(&c.id) == category)
            .unwrap_or(0);
        if let Some(category) = space.categories.get_mut(at) {
            category.chats.push(chat.clone());
        }
    }

    pub fn unassign(&mut self, chat: &ConversationId) {
        self.take_out(chat);
    }

    /// Moves a chat to `index` within a category, from wherever it is.
    pub fn move_chat(&mut self, chat: &ConversationId, category: &CategoryId, index: usize) {
        let owner = self
            .data
            .spaces
            .values()
            .find(|s| s.categories.iter().any(|c| c.id == *category))
            .map(|s| s.id.clone());
        let Some(owner) = owner else { return };
        self.take_out(chat);
        if let Some(category) = self.category_mut(&owner, category) {
            let index = index.min(category.chats.len());
            category.chats.insert(index, chat.clone());
        }
    }

    pub fn add_category(&mut self, space: &SpaceId, name: &str) -> Option<CategoryId> {
        let space = self.data.spaces.get_mut(space)?;
        let id = CategoryId((self.new_id)("cat"));
        let name = trim(name);
        space.categories.push(Category {
            id: id.clone(),
            name: if name.is_empty() {
                "New category"
            } else {
                name
            }
            .to_owned(),
            collapsed: false,
            chats: Vec::new(),
        });
        Some(id)
    }

    pub fn rename_category(&mut self, space: &SpaceId, category: &CategoryId, name: &str) {
        let name = trim(name);
        if !name.is_empty()
            && let Some(category) = self.category_mut(space, category)
        {
            name.clone_into(&mut category.name);
        }
    }

    /// Its chats move to the first one left. The last category stays.
    pub fn remove_category(&mut self, space: &SpaceId, category: &CategoryId) -> bool {
        let Some(space) = self.data.spaces.get_mut(space) else {
            return false;
        };
        if space.categories.len() <= 1 {
            return false;
        }
        let Some(at) = space.categories.iter().position(|c| c.id == *category) else {
            return false;
        };
        let removed = space.categories.remove(at);
        space.categories[0].chats.extend(removed.chats);
        true
    }

    pub fn toggle_category(&mut self, space: &SpaceId, category: &CategoryId) {
        if let Some(category) = self.category_mut(space, category) {
            category.collapsed = !category.collapsed;
        }
    }

    pub fn move_category(&mut self, space: &SpaceId, category: &CategoryId, index: usize) {
        let Some(space) = self.data.spaces.get_mut(space) else {
            return;
        };
        if let Some(from) = space.categories.iter().position(|c| c.id == *category) {
            let moved = space.categories.remove(from);
            let index = index.min(space.categories.len());
            space.categories.insert(index, moved);
        }
    }

    pub fn move_rail_entry(&mut self, from: usize, to: usize) {
        let rail = &mut self.data.rail;
        if from < rail.len() && from != to {
            let entry = rail.remove(from);
            rail.insert(to.min(rail.len()), entry);
        }
    }

    /// Dragging `dragged` onto `target` makes a folder where `target` is, or joins its folder.
    pub fn create_folder(
        &mut self,
        target: &SpaceId,
        dragged: &SpaceId,
        name: Option<&str>,
    ) -> Option<FolderId> {
        if target == dragged
            || !self.data.spaces.contains_key(target)
            || !self.data.spaces.contains_key(dragged)
        {
            return None;
        }
        // Already together: taking it apart first would reset the folder's name and colour.
        let shared = self.data.rail.iter().find_map(|e| match e {
            RailEntry::Folder(f) if f.spaces.contains(target) && f.spaces.contains(dragged) => {
                Some(f.id.clone())
            }
            _ => None,
        });
        if shared.is_some() {
            return shared;
        }
        let mut rail = without_space(&self.data.rail, dragged);
        let at = rail.iter().position(|e| e.spaces().contains(target))?;
        let id = match &mut rail[at] {
            RailEntry::Folder(folder) => {
                folder.spaces.push(dragged.clone());
                folder.id.clone()
            }
            RailEntry::Space(_) => {
                let id = FolderId((self.new_id)("folder"));
                rail[at] = RailEntry::Folder(Folder {
                    id: id.clone(),
                    name: name.unwrap_or("Folder").to_owned(),
                    collapsed: false,
                    spaces: vec![target.clone(), dragged.clone()],
                    hue: None,
                });
                id
            }
        };
        self.data.rail = rail;
        Some(id)
    }

    /// The space goes right after where its folder was.
    pub fn remove_from_folder(&mut self, space: &SpaceId) {
        let held = |e: &RailEntry| matches!(e, RailEntry::Folder(f) if f.spaces.contains(space));
        let Some(at) = self.data.rail.iter().position(held) else {
            return;
        };
        let mut rail = without_space(&self.data.rail, space);
        rail.insert((at + 1).min(rail.len()), RailEntry::Space(space.clone()));
        self.data.rail = rail;
    }

    pub fn toggle_folder(&mut self, folder: &FolderId) {
        if let Some(folder) = self.folder_mut(folder) {
            folder.collapsed = !folder.collapsed;
        }
    }

    pub fn rename_folder(&mut self, folder: &FolderId, name: &str) {
        let name = trim(name);
        if !name.is_empty()
            && let Some(folder) = self.folder_mut(folder)
        {
            truncate_units(name, FOLDER_NAME_MAX).clone_into(&mut folder.name);
        }
    }

    /// `None` clears the tint.
    pub fn set_folder_hue(&mut self, folder: &FolderId, hue: Option<f64>) {
        if let Some(folder) = self.folder_mut(folder) {
            folder.hue = hue.map(Hue::new);
        }
    }

    /// Its spaces take the folder's place, in order.
    pub fn dissolve_folder(&mut self, folder: &FolderId) {
        let rail = std::mem::take(&mut self.data.rail);
        self.data.rail = rail
            .into_iter()
            .flat_map(|entry| match entry {
                RailEntry::Folder(f) if f.id == *folder => {
                    f.spaces.into_iter().map(RailEntry::Space).collect()
                }
                other => vec![other],
            })
            .collect();
    }

    /// Puts a space or folder before or after another. A space is taken out of its folder first.
    pub fn place_rail_entry(&mut self, entry: &RailRef, target: &RailRef, position: Position) {
        if entry == target {
            return;
        }
        let is = |e: &RailEntry, wanted: &RailRef| match (e, wanted) {
            (RailEntry::Space(a), RailRef::Space(b)) => a == b,
            (RailEntry::Folder(f), RailRef::Folder(b)) => f.id == *b,
            _ => false,
        };
        let mut rail = self.data.rail.clone();
        let moving = if let Some(at) = rail.iter().position(|e| is(e, entry)) {
            rail.remove(at)
        } else {
            let RailRef::Space(space) = entry else { return };
            if !rail.iter().any(|e| e.spaces().contains(space)) {
                return;
            }
            rail = without_space(&rail, space);
            RailEntry::Space(space.clone())
        };
        // A folder that lost a space may have turned the target into a plain space.
        let found = rail.iter().position(|e| {
            is(e, target)
                || matches!((e, target), (RailEntry::Folder(f), RailRef::Space(s)) if f.spaces.contains(s))
        });
        let Some(at) = found else { return };
        let at = match position {
            Position::Before => at,
            Position::After => at + 1,
        };
        rail.insert(at, moving);
        self.data.rail = rail;
    }

    pub fn toggle_home_section(&mut self, section: HomeSection) {
        let home = &mut self.data.home_collapsed;
        let flag = match section {
            HomeSection::Conversations => &mut home.conversations,
            HomeSection::Direct => &mut home.direct,
            HomeSection::Groups => &mut home.groups,
        };
        *flag = !*flag;
    }

    pub fn seed_defaults(&mut self, seeds: &[SpaceSeed]) {
        if self.data.seeded {
            return;
        }
        // A chat is filed once: the first seed that lists it keeps it.
        let mut placed = HashSet::new();
        for seed in seeds {
            let id = self.create_space(&SpaceInput {
                name: &seed.name,
                emoji: seed.emoji.as_deref(),
                ..SpaceInput::default()
            });
            let mut categories: VecDeque<(&str, Vec<ConversationId>)> = seed
                .categories
                .iter()
                .map(|(name, chats)| {
                    let fresh = chats.iter().filter(|c| placed.insert((*c).clone()));
                    (name.as_str(), fresh.cloned().collect())
                })
                .collect();
            let Some(space) = self.data.spaces.get_mut(&id) else {
                continue;
            };
            if let Some((name, chats)) = categories.pop_front() {
                name.clone_into(&mut space.categories[0].name);
                space.categories[0].chats = chats;
            }
            for (name, chats) in categories {
                space.categories.push(Category {
                    id: CategoryId((self.new_id)("cat")),
                    name: name.to_owned(),
                    collapsed: false,
                    chats,
                });
            }
        }
        self.data.seeded = true;
    }
}

/// The longest start of `text` with at most `max` UTF-16 units, without splitting a character.
pub(crate) fn truncate_units(text: &str, max: usize) -> &str {
    let mut units = 0;
    let end = text.char_indices().find(|(_, c)| {
        units += c.len_utf16();
        units > max
    });
    end.map_or(text, |(at, _)| &text[..at])
}

/// Any stored string is kept, whether or not it reads as a chat id.
fn chat_id(value: &str) -> Option<ConversationId> {
    ConversationId::deserialize(IntoDeserializer::<ValueError>::into_deserializer(value)).ok()
}

fn text_of<'a>(value: &'a Json, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Json::as_str)
}

fn flag(value: &Json, key: &str) -> bool {
    value.get(key).and_then(Json::as_bool) == Some(true)
}

fn items<'a>(value: &'a Json, key: &str) -> &'a [Json] {
    value.get(key).and_then(Json::as_array).unwrap_or_default()
}

fn hue_of(value: &Json) -> Option<Hue> {
    value.get("hue").and_then(Json::as_f64).map(Hue::new)
}

fn parse_space(value: &Json) -> Option<Space> {
    let categories: Vec<Category> = items(value, "categories")
        .iter()
        .filter_map(|c| {
            Some(Category {
                id: text_of(c, "id")?.into(),
                name: text_of(c, "name")?.to_owned(),
                collapsed: flag(c, "collapsed"),
                chats: items(c, "conversationIds")
                    .iter()
                    .filter_map(|id| chat_id(id.as_str()?))
                    .collect(),
            })
        })
        .collect();
    Some(Space {
        id: text_of(value, "id")?.into(),
        name: text_of(value, "name")?.to_owned(),
        hue: hue_of(value).unwrap_or(Hue(1)),
        muted: flag(value, "muted"),
        emoji: text_of(value, "emoji").map(str::to_owned),
        categories,
    })
    .filter(|s| !s.categories.is_empty())
}

fn parse_rail_entry(value: &Json, spaces: &IndexMap<SpaceId, Space>) -> Option<RailEntry> {
    let known = |id: &str| Some(SpaceId::from(id)).filter(|id| spaces.contains_key(id));
    match text_of(value, "type")? {
        "space" => known(text_of(value, "id")?).map(RailEntry::Space),
        "folder" => {
            value.get("spaceIds").and_then(Json::as_array)?;
            let held: Vec<SpaceId> = items(value, "spaceIds")
                .iter()
                .filter_map(|id| known(id.as_str()?))
                .collect();
            let folder = Folder {
                id: text_of(value, "id")?.into(),
                name: text_of(value, "name").unwrap_or("Folder").to_owned(),
                collapsed: flag(value, "collapsed"),
                spaces: held,
                hue: hue_of(value),
            };
            (!folder.spaces.is_empty()).then_some(RailEntry::Folder(folder))
        }
        _ => None,
    }
}

/// The record `snowdrop.spaces`.
#[derive(Clone, Copy, Debug)]
pub struct SpacesSchema;

impl Schema for SpacesSchema {
    type Data = SpacesData;

    fn key(&self) -> &'static str {
        "snowdrop.spaces"
    }

    fn version(&self) -> u32 {
        1
    }

    fn defaults(&self) -> SpacesData {
        SpacesData::default()
    }

    /// Repairs what hand-edited or buggy data may break: a chat is in one category, ids are
    /// unique, and each space is on the rail once.
    fn parse(&self, data: Json) -> Option<SpacesData> {
        data.as_object()?;
        let mut spaces = IndexMap::new();
        let (mut seen_chats, mut seen_categories) = (HashSet::new(), HashSet::new());
        let stored = data.get("spaces").and_then(Json::as_object);
        for raw in stored.into_iter().flat_map(IndexMap::values) {
            let Some(mut space) = parse_space(raw) else {
                continue;
            };
            if spaces.contains_key(&space.id) {
                continue;
            }
            space
                .categories
                .retain(|c| seen_categories.insert(c.id.clone()));
            for category in &mut space.categories {
                category.chats.retain(|c| seen_chats.insert(c.clone()));
            }
            if !space.categories.is_empty() {
                spaces.insert(space.id.clone(), space);
            }
        }
        let mut on_rail = HashSet::new();
        let mut rail = Vec::new();
        for raw in items(&data, "rail") {
            match parse_rail_entry(raw, &spaces) {
                Some(RailEntry::Space(id)) => {
                    if on_rail.insert(id.clone()) {
                        rail.push(RailEntry::Space(id));
                    }
                }
                Some(RailEntry::Folder(mut folder)) => {
                    let mut held = std::mem::take(&mut folder.spaces);
                    held.retain(|id| on_rail.insert(id.clone()));
                    rail.extend(folder_of(&folder, held));
                }
                None => {}
            }
        }
        // A space missing from the rail could not be reached.
        for id in spaces.keys() {
            if !on_rail.contains(id) {
                rail.push(RailEntry::Space(id.clone()));
            }
        }
        let home = data.get("homeCollapsed").cloned().unwrap_or_default();
        Some(SpacesData {
            spaces,
            rail,
            home_collapsed: HomeCollapsed {
                conversations: flag(&home, "conversations"),
                direct: flag(&home, "direct"),
                groups: flag(&home, "groups"),
            },
            seeded: flag(&data, "seeded"),
        })
    }

    fn write(&self, data: &SpacesData) -> Json {
        let space = |s: &Space| {
            let categories = s.categories.iter().map(|c| {
                Json::object([
                    ("id", Json::from(c.id.as_str())),
                    ("name", Json::from(c.name.as_str())),
                    ("collapsed", Json::from(c.collapsed)),
                    (
                        "conversationIds",
                        Json::array(c.chats.iter().map(ConversationId::as_ref)),
                    ),
                ])
            });
            let mut fields = vec![
                ("id", Json::from(s.id.as_str())),
                ("name", Json::from(s.name.as_str())),
                ("hue", Json::from(s.hue.0)),
                ("muted", Json::from(s.muted)),
                ("categories", Json::array(categories)),
            ];
            if let Some(emoji) = &s.emoji {
                fields.push(("emoji", Json::from(emoji.as_str())));
            }
            Json::object(fields)
        };
        let entry = |e: &RailEntry| match e {
            RailEntry::Space(id) => Json::object([
                ("type", Json::from("space")),
                ("id", Json::from(id.as_str())),
            ]),
            RailEntry::Folder(f) => {
                let mut fields = vec![
                    ("type", Json::from("folder")),
                    ("id", Json::from(f.id.as_str())),
                    ("name", Json::from(f.name.as_str())),
                    ("collapsed", Json::from(f.collapsed)),
                    (
                        "spaceIds",
                        Json::array(f.spaces.iter().map(SpaceId::as_str)),
                    ),
                ];
                if let Some(hue) = f.hue {
                    fields.push(("hue", Json::from(hue.0)));
                }
                Json::object(fields)
            }
        };
        let home = data.home_collapsed;
        Json::object([
            (
                "spaces",
                Json::object(data.spaces.iter().map(|(k, v)| (k.as_str(), space(v)))),
            ),
            ("rail", Json::array(data.rail.iter().map(entry))),
            (
                "homeCollapsed",
                Json::object([
                    ("conversations", Json::from(home.conversations)),
                    ("direct", Json::from(home.direct)),
                    ("groups", Json::from(home.groups)),
                ]),
            ),
            ("seeded", Json::from(data.seeded)),
        ])
    }
}
