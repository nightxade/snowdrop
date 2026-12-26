//! How the chats of a place are divided into the sections of the list.

use std::collections::{HashMap, HashSet};
use std::fmt;

use snowdrop_core::stores::spaces::{CategoryId, HomeSection, SpacesData};
use snowdrop_core::stores::ui::Place;
use snowdrop_core::stores::views::Row;
use snowdrop_domain::ConversationId;
use snowdrop_domain::ids::ConversationKind;

use crate::row::ChatRow;

/// What the sidebar lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatList {
    /// Before the first sync there is nothing to show yet.
    pub ready: bool,
    /// Messages from before still arrive.
    pub busy: bool,
    pub place: Place,
    pub selected: Option<ConversationId>,
    pub sections: Vec<ShownSection>,
    /// How many chats of the place are archived.
    pub archived: usize,
    /// The archive, when it is what is shown instead of the sections.
    pub archive: Option<Vec<ChatRow>>,
}

impl ChatList {
    /// The chats on screen from top to bottom, the archive's while it is open.
    pub fn order(&self) -> impl Iterator<Item = &ConversationId> {
        let sections = self.sections.iter().flat_map(|section| &section.rows);
        let (archive, sections) = match &self.archive {
            Some(rows) => (rows.as_slice(), None),
            None => (Default::default(), Some(sections)),
        };
        archive
            .iter()
            .chain(sections.into_iter().flatten())
            .map(|row| &row.chat)
    }

    /// Not even an archived chat.
    pub fn is_empty(&self) -> bool {
        self.archived == 0 && self.sections.iter().all(|section| section.chats == 0)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ShownSection {
    pub id: SectionId,
    pub title: String,
    pub collapsed: bool,
    /// How many there are, shown or not.
    pub chats: usize,
    pub rows: Vec<ChatRow>,
}

impl fmt::Debug for ShownSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShownSection").finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SectionId {
    Home(HomeSection),
    Category(CategoryId),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Section {
    pub id: SectionId,
    pub title: String,
    pub collapsed: bool,
    /// In the order shown: the pinned ones lead.
    pub chats: Vec<ConversationId>,
    pub pinned: usize,
}

impl fmt::Debug for Section {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Section").finish_non_exhaustive()
    }
}

impl Section {
    fn new(id: SectionId, title: &str, collapsed: bool, rows: &[&Row]) -> Self {
        let (mut chats, rest): (Vec<&Row>, Vec<&Row>) =
            rows.iter().partition(|row| row.local.pinned);
        let pinned = chats.len();
        chats.extend(rest);
        Self {
            id,
            title: title.to_owned(),
            collapsed,
            chats: chats
                .into_iter()
                .map(|row| row.conversation.id.clone())
                .collect(),
            pinned,
        }
    }

    /// A collapsed section still shows what is pinned (S5), the open chat, and what has a mark of
    /// its own.
    pub(crate) fn visible(
        &self,
        selected: Option<&ConversationId>,
        needs_attention: impl Fn(&ConversationId) -> bool,
    ) -> impl Iterator<Item = &ConversationId> {
        self.chats
            .iter()
            .enumerate()
            .filter(move |(at, chat)| {
                !self.collapsed
                    || *at < self.pinned
                    || Some(*chat) == selected
                    || needs_attention(chat)
            })
            .map(|(_, chat)| chat)
    }
}

/// `rows` come with the latest first, and stay so within what is pinned and what is not.
pub(crate) fn sections_of(
    place: &Place,
    rows: &[Row],
    spaces: &SpacesData,
    split_home: bool,
) -> Vec<Section> {
    match place {
        Place::Home => home(rows, spaces, split_home),
        Place::Space(space) => {
            let known: HashMap<&ConversationId, &Row> =
                rows.iter().map(|row| (&row.conversation.id, row)).collect();
            let categories = spaces.get(space).map_or(&[][..], |space| &space.categories);
            categories
                .iter()
                .map(|category| {
                    let shown: Vec<&Row> = category
                        .chats
                        .iter()
                        .filter_map(|chat| known.get(chat).copied())
                        .filter(|row| !row.local.archived)
                        .collect();
                    let id = SectionId::Category(category.id.clone());
                    Section::new(id, &category.name, category.collapsed, &shown)
                })
                .collect()
        }
    }
}

/// Every direct chat, and the groups in no space.
fn home(rows: &[Row], spaces: &SpacesData, split: bool) -> Vec<Section> {
    let shown = in_place(rows, &Place::Home, spaces).filter(|row| !row.local.archived);
    let collapsed = spaces.home_collapsed();
    let section = |id, title, collapsed, rows: &[&Row]| {
        Section::new(SectionId::Home(id), title, collapsed, rows)
    };
    let mut sections = if split {
        let (direct, groups): (Vec<_>, Vec<_>) =
            shown.partition(|row| row.conversation.kind == ConversationKind::Direct);
        vec![
            section(
                HomeSection::Direct,
                "Direct Messages",
                collapsed.direct,
                &direct,
            ),
            section(HomeSection::Groups, "Groups", collapsed.groups, &groups),
        ]
    } else {
        let id = HomeSection::Conversations;
        let rows: Vec<_> = shown.collect();
        vec![section(id, "Conversations", collapsed.conversations, &rows)]
    };
    sections.retain(|section| !section.chats.is_empty());
    sections
}

/// The archived chats of a place: each keeps to where it was.
pub(crate) fn archived_in(place: &Place, rows: &[Row], spaces: &SpacesData) -> Vec<ConversationId> {
    in_place(rows, place, spaces)
        .filter(|row| row.local.archived)
        .map(|row| row.conversation.id.clone())
        .collect()
}

fn in_place<'a>(
    rows: &'a [Row],
    place: &Place,
    spaces: &SpacesData,
) -> impl Iterator<Item = &'a Row> {
    let home = *place == Place::Home;
    let filed: HashSet<ConversationId> = spaces
        .all()
        .filter(|space| home || *place == Place::Space(space.id.clone()))
        .flat_map(|space| &space.categories)
        .flat_map(|category| &category.chats)
        .cloned()
        .collect();
    rows.iter().filter(move |row| {
        let filed = filed.contains(&row.conversation.id);
        if home {
            !filed || row.conversation.kind == ConversationKind::Direct
        } else {
            filed
        }
    })
}
