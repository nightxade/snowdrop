//! The spaces down the side, and what each has that is new.

use std::fmt;

use snowdrop_core::stores::conversations::is_muted;
use snowdrop_core::stores::spaces::{Folder, FolderId, RailEntry, Space, SpaceId};
use snowdrop_core::stores::ui::Place;
use snowdrop_core::stores::views::{Attention, attention_of};
use snowdrop_domain::ConversationId;
use snowdrop_domain::color::initials_for;

use crate::hold::Hold;
use crate::look::Look;
use crate::row::unread_label;

/// The marks on a tile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    /// Something unread that is not muted.
    pub unread: bool,
    /// These count even when muted.
    pub mentions: u32,
}

impl Marks {
    /// A tile's name with its marks, for a screen reader.
    pub fn label(self, name: &str) -> String {
        match unread_label(self.unread, self.mentions) {
            Some(marks) => format!("{name}, {marks}"),
            None => name.to_owned(),
        }
    }

    pub(crate) fn with(self, other: Self) -> Self {
        Self {
            unread: self.unread || other.unread,
            mentions: self.mentions + other.mentions,
        }
    }
}

impl From<Attention> for Marks {
    fn from(of: Attention) -> Self {
        Self {
            unread: of.has_unread,
            mentions: of.mentions,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rail {
    pub home: Marks,
    /// What is shown beside the rail.
    pub place: Place,
    pub tiles: Vec<Tile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tile {
    Space(SpaceTile),
    Folder(FolderTile),
}

#[derive(Clone, PartialEq, Eq)]
pub struct SpaceTile {
    pub id: SpaceId,
    pub name: String,
    pub emoji: Option<String>,
    pub hue: u8,
    pub marks: Marks,
}

#[derive(Clone, PartialEq, Eq)]
pub struct FolderTile {
    pub id: FolderId,
    pub name: String,
    pub hue: Option<u8>,
    pub collapsed: bool,
    pub spaces: Vec<SpaceTile>,
    pub marks: Marks,
}

impl fmt::Debug for SpaceTile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpaceTile").finish_non_exhaustive()
    }
}

impl fmt::Debug for FolderTile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FolderTile").finish_non_exhaustive()
    }
}

impl SpaceTile {
    /// What is written on the tile.
    pub fn face(&self) -> String {
        self.emoji
            .clone()
            .unwrap_or_else(|| initials_for(&self.name))
    }

    /// What is written on it when it is small, in a closed folder.
    pub fn small_face(&self) -> String {
        self.emoji.clone().unwrap_or_else(|| {
            let initials = initials_for(&self.name);
            initials.chars().take(1).collect()
        })
    }
}

impl FolderTile {
    /// Whether the open space is in it.
    pub fn holds(&self, place: &Place) -> bool {
        matches!(place, Place::Space(id) if self.spaces.iter().any(|space| space.id == *id))
    }

    /// What a screen reader says for it: its marks only show on it while it is closed.
    pub fn label(&self) -> String {
        if self.collapsed {
            let name = format!("{} folder, {} spaces", self.name, self.spaces.len());
            self.marks.label(&name)
        } else {
            format!("Collapse {} folder", self.name)
        }
    }
}

impl Rail {
    pub(crate) fn of(look: &Look<'_>, hold: &Hold, place: &Place) -> Self {
        let home = look
            .conversations
            .all()
            .filter(|chat| look.spaces.is_in_home(&chat.id, chat.kind))
            .map(|chat| &chat.id);
        Self {
            home: marks(look, hold, home),
            place: place.clone(),
            tiles: look
                .spaces
                .rail()
                .iter()
                .filter_map(|entry| match entry {
                    RailEntry::Space(id) => space(look, hold, id).map(Tile::Space),
                    RailEntry::Folder(entry) => Some(Tile::Folder(folder(look, hold, entry))),
                })
                .collect(),
        }
    }
}

fn space(look: &Look<'_>, hold: &Hold, id: &SpaceId) -> Option<SpaceTile> {
    let space: &Space = look.spaces.get(id)?;
    // A chat filed here that is not known shows nothing to open, so it lights nothing.
    let chats = space
        .categories
        .iter()
        .flat_map(|category| &category.chats)
        .filter(|chat| look.conversations.get(chat).is_some());
    let marks = marks(look, hold, chats);
    Some(SpaceTile {
        id: id.clone(),
        name: space.name.clone(),
        emoji: space.emoji.clone(),
        hue: space.hue.get(),
        marks: Marks {
            unread: marks.unread && !space.muted,
            ..marks
        },
    })
}

fn folder(look: &Look<'_>, hold: &Hold, folder: &Folder) -> FolderTile {
    let spaces: Vec<SpaceTile> = folder
        .spaces
        .iter()
        .filter_map(|id| space(look, hold, id))
        .collect();
    FolderTile {
        id: folder.id.clone(),
        name: folder.name.clone(),
        hue: folder.hue.map(snowdrop_core::stores::spaces::Hue::get),
        collapsed: folder.collapsed,
        marks: spaces
            .iter()
            .fold(Marks::default(), |sum, space| sum.with(space.marks)),
        spaces,
    }
}

/// Archived chats count for nothing.
fn marks<'a>(
    look: &Look<'_>,
    hold: &Hold,
    chats: impl Iterator<Item = &'a ConversationId>,
) -> Marks {
    chats
        .map(|chat| (chat, look.organisation(chat)))
        .filter(|(_, local)| !local.archived)
        .map(|(chat, local)| {
            let muted = is_muted(local.muted, look.now);
            let one = attention_of(hold.counted(look, chat), muted, local.marked_unread);
            Marks::from(one)
        })
        .fold(Marks::default(), Marks::with)
}
