//! What the quick switcher finds: chats, spaces and commands by a part of their name.
//!
//! `>` as the first character finds only commands, `@` people, `#` groups and `*` spaces.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use snowdrop_core::commands::{Commands, core_ids};
use snowdrop_core::stores::conversations::Unread;
use snowdrop_core::stores::spaces::SpaceId;
use snowdrop_core::stores::views::{Attention, TitleOrder, attention_of, conversation_rows};
use snowdrop_domain::ConversationId;
use snowdrop_domain::fuzzy::{FuzzyMatch, fuzzy_match};
use snowdrop_domain::ids::{ConversationKind, Millis};
use snowdrop_domain::text::{is_space, trim};

use crate::overview::Overview;
use crate::rail::Marks;

/// As many as are listed.
const MOST: usize = 30;
const MOST_RECENT: usize = 8;
/// Most people look for a place: commands come a little later, less so if a word of theirs begins
/// with what was typed.
const COMMAND: f64 = 6.0;
const COMMAND_AT_WORD: f64 = 2.0;
/// What is worse than this part of the best is left out.
const FLOOR: f64 = 0.4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Commands,
    People,
    Groups,
    Spaces,
}

impl Scope {
    /// Those with a character of their own.
    pub const NARROW: [Self; 4] = [Self::Commands, Self::People, Self::Groups, Self::Spaces];

    pub fn prefix(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Commands => ">",
            Self::People => "@",
            Self::Groups => "#",
            Self::Spaces => "*",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Commands => "Commands",
            Self::People => "People",
            Self::Groups => "Groups",
            Self::Spaces => "Spaces",
        }
    }

    /// Where to look for what was typed, and what for.
    pub fn of(typed: &str) -> (Self, &str) {
        let typed = trim(typed);
        let narrow = Self::NARROW
            .into_iter()
            .find_map(|scope| Some((scope, trim(typed.strip_prefix(scope.prefix())?))));
        narrow.unwrap_or((Self::All, typed))
    }

    fn holds(self, kind: ConversationKind) -> bool {
        match self {
            Self::All => true,
            Self::People => kind == ConversationKind::Direct,
            Self::Groups => kind == ConversationKind::Group,
            Self::Commands | Self::Spaces => false,
        }
    }
}

/// A chat that can be found.
#[derive(Clone)]
pub struct Chat {
    pub id: ConversationId,
    pub kind: ConversationKind,
    pub title: String,
    pub last_activity_at: Millis,
    pub archived: bool,
    pub unread: Unread,
    /// Itself, or its space.
    pub muted: bool,
    pub marked_unread: bool,
}

#[derive(Clone)]
pub struct Space {
    pub id: SpaceId,
    pub name: String,
    pub emoji: Option<String>,
    pub hue: u8,
    pub chats: Vec<ConversationId>,
}

#[derive(Clone, Debug)]
pub struct Order {
    pub id: String,
    pub title: String,
    pub category: Option<String>,
}

/// All that can be found.
#[derive(Clone, Default)]
pub struct Places {
    /// The latest first.
    pub chats: Vec<Chat>,
    pub spaces: Vec<Space>,
    pub commands: Vec<Order>,
    /// Not listed as recent: the user is there.
    pub open: Option<ConversationId>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Hit {
    pub title: String,
    /// Which characters of the title were typed, in UTF-16 units.
    pub marks: Vec<usize>,
    pub what: What,
}

#[derive(Clone, PartialEq, Eq)]
pub enum What {
    Chat(FoundChat),
    Space {
        id: SpaceId,
        emoji: Option<String>,
        hue: u8,
        marks: Marks,
    },
    Command {
        id: String,
        category: Option<String>,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub struct FoundChat {
    pub id: ConversationId,
    pub kind: ConversationKind,
    /// The one it is in, and its name. Only groups are in one.
    pub space: Option<(SpaceId, String)>,
    pub marks: Marks,
    pub muted: bool,
    pub archived: bool,
}

/// They hold names, which no log may.
macro_rules! quiet {
    ($($of:ident),*) => {$(
        impl fmt::Debug for $of {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($of)).finish_non_exhaustive()
            }
        }
    )*};
}
quiet!(Chat, Space, Places, Hit, What, FoundChat);

impl What {
    fn is_archived(&self) -> bool {
        matches!(self, Self::Chat(chat) if chat.archived)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub heading: String,
    pub hits: Vec<Hit>,
}

struct Scored {
    hit: Hit,
    score: f64,
}

/// The best first, and archived chats after others as good.
fn best(mut found: Vec<Scored>) -> Vec<Hit> {
    found.sort_by(|a, b| {
        let by_score = b.score.total_cmp(&a.score);
        by_score.then(a.hit.what.is_archived().cmp(&b.hit.what.is_archived()))
    });
    let best = found.first().map_or(0.0, |found| found.score);
    found
        .into_iter()
        .filter(|found| best <= 0.0 || found.score >= best * FLOOR)
        .take(MOST)
        .map(|found| found.hit)
        .collect()
}

/// Whether what was found begins where a word does.
fn is_at_word(title: &str, found: &FuzzyMatch) -> bool {
    let Some(&first) = found.indices.first() else {
        return false;
    };
    let mut at = 0;
    let before = title.chars().take_while(|c| {
        at += c.len_utf16();
        at <= first
    });
    before
        .last()
        .is_none_or(|c| is_space(c) || "-_./#@:·".contains(c))
}

impl Places {
    /// What is listed for what the user typed.
    pub fn search(&self, typed: &str, order: &TitleOrder) -> Vec<Section> {
        let (scope, text) = Scope::of(typed);
        self.search_in(scope, text, order)
    }

    /// The same, where the scope is known: in `text` nothing is a prefix.
    pub fn search_in(&self, scope: Scope, text: &str, order: &TitleOrder) -> Vec<Section> {
        let text = trim(text);
        if text.is_empty() {
            return self.browse(scope, order);
        }
        let mut hits = self.scored(text, |chat| scope.holds(chat.kind));
        if matches!(scope, Scope::All | Scope::Spaces) {
            let spaces = self.spaces.iter().filter_map(|space| {
                let found = fuzzy_match(text, &space.name)?;
                Some(Scored {
                    score: found.score,
                    hit: self.space(space, found.indices),
                })
            });
            hits.extend(spaces);
        }
        if matches!(scope, Scope::All | Scope::Commands) {
            let commands = self.commands.iter().filter_map(|command| {
                let found = fuzzy_match(text, &command.title)?;
                let later = match scope {
                    Scope::All if is_at_word(&command.title, &found) => COMMAND_AT_WORD,
                    Scope::All => COMMAND,
                    _ => 0.0,
                };
                Some(Scored {
                    score: found.score - later,
                    hit: command.hit(found.indices),
                })
            });
            hits.extend(commands);
        }
        section("Best matches", best(hits)).into_iter().collect()
    }

    /// The chats of one kind with a title like `text`, which is no query: nothing is a prefix.
    pub fn chats_like(&self, text: &str, kind: ConversationKind) -> Vec<Hit> {
        let text = trim(text);
        if text.is_empty() {
            return Vec::new();
        }
        best(self.scored(text, |chat| chat.kind == kind))
    }

    fn scored(&self, text: &str, is_wanted: impl Fn(&Chat) -> bool) -> Vec<Scored> {
        let homes = self.homes();
        let chats = self.chats.iter().filter(|chat| is_wanted(chat));
        let scored = chats.filter_map(|chat| {
            let found = fuzzy_match(text, &chat.title)?;
            // So little that it only decides between names that are as good.
            let new = match chat.unread {
                Unread { mentions: 1.., .. } => 2.0,
                Unread { count: 1.., .. } => 1.0,
                Unread { .. } => 0.0,
            };
            let hit = chat.hit(&homes, found.indices);
            let score = found.score + new;
            Some(Scored { hit, score })
        });
        scored.collect()
    }

    /// What there is while nothing is typed.
    fn browse(&self, scope: Scope, order: &TitleOrder) -> Vec<Section> {
        match scope {
            Scope::Commands => self.by_category(order),
            Scope::Spaces => {
                let spaces = self.spaces.iter().map(|space| self.space(space, vec![]));
                section("Spaces", spaces.collect()).into_iter().collect()
            }
            Scope::All | Scope::People | Scope::Groups => self.new_and_recent(scope),
        }
    }

    fn by_category(&self, order: &TitleOrder) -> Vec<Section> {
        let mut commands: Vec<_> = self.commands.iter().collect();
        commands.sort_by(|a, b| order.compare(&a.title, &b.title));
        let mut categories: BTreeMap<&str, Vec<Hit>> = BTreeMap::new();
        for command in commands {
            let category = command.category.as_deref().unwrap_or("Other");
            let hits = categories.entry(category).or_default();
            hits.push(command.hit(vec![]));
        }
        let mut sections: Vec<_> = categories
            .into_iter()
            .filter_map(|(heading, hits)| section(heading, hits))
            .collect();
        sections.sort_by(|a, b| order.compare(&a.heading, &b.heading));
        sections
    }

    fn new_and_recent(&self, scope: Scope) -> Vec<Section> {
        let homes = self.homes();
        let listed = |chat: &&Chat| scope.holds(chat.kind) && !chat.archived;
        let is_new = |chat: &&Chat| chat.attention().is_needed();
        let mut new: Vec<_> = self.chats.iter().filter(listed).filter(is_new).collect();
        new.sort_by_key(|chat| {
            let mentions = std::cmp::Reverse(chat.unread.mentions);
            (mentions, std::cmp::Reverse(chat.last_activity_at))
        });
        let known: HashSet<_> = new.iter().map(|chat| &chat.id).collect();
        let is_here = |chat: &&Chat| Some(&chat.id) == self.open.as_ref();
        let recent = self.chats.iter().filter(listed);
        let recent = recent.filter(|chat| !known.contains(&chat.id) && !is_here(chat));
        let hit = |chat: &Chat| chat.hit(&homes, vec![]);
        let room = MOST.saturating_sub(new.len()).min(MOST_RECENT);
        let recent = recent.take(room).map(hit).collect();
        let new = new.into_iter().take(MOST).map(hit).collect();
        [section("Unread", new), section("Recent", recent)]
            .into_iter()
            .flatten()
            .collect()
    }

    /// The space each chat is in.
    fn homes(&self) -> HashMap<&ConversationId, &Space> {
        let spaces = self.spaces.iter();
        let filed = spaces.flat_map(|space| space.chats.iter().map(move |chat| (chat, space)));
        filed.collect()
    }

    /// Its marks are those on the rail.
    fn space(&self, space: &Space, marks: Vec<usize>) -> Hit {
        let filed: HashSet<_> = space.chats.iter().collect();
        let chats = self.chats.iter();
        let chats = chats.filter(|chat| !chat.archived && filed.contains(&chat.id));
        let news = chats
            .map(|chat| Marks::from(chat.attention()))
            .fold(Marks::default(), Marks::with);
        Hit {
            title: space.name.clone(),
            marks,
            what: What::Space {
                id: space.id.clone(),
                emoji: space.emoji.clone(),
                hue: space.hue,
                marks: news,
            },
        }
    }
}

fn section(heading: &str, hits: Vec<Hit>) -> Option<Section> {
    (!hits.is_empty()).then(|| Section {
        heading: heading.to_owned(),
        hits,
    })
}

impl Chat {
    fn attention(&self) -> Attention {
        attention_of(self.unread, self.muted, self.marked_unread)
    }

    fn hit(&self, homes: &HashMap<&ConversationId, &Space>, marks: Vec<usize>) -> Hit {
        let space = homes
            .get(&self.id)
            .filter(|_| self.kind == ConversationKind::Group);
        Hit {
            title: self.title.clone(),
            marks,
            what: What::Chat(FoundChat {
                id: self.id.clone(),
                kind: self.kind,
                space: space.map(|space| (space.id.clone(), space.name.clone())),
                marks: self.attention().into(),
                muted: self.muted,
                archived: self.archived,
            }),
        }
    }
}

impl Order {
    fn hit(&self, marks: Vec<usize>) -> Hit {
        Hit {
            title: self.title.clone(),
            marks,
            what: What::Command {
                id: self.id.clone(),
                category: self.category.clone(),
            },
        }
    }
}

impl Overview {
    /// All that can be found now. What cannot be done now is no command.
    pub fn places(&self, commands: &Commands) -> Places {
        let of_command = |command: &snowdrop_core::commands::Registered| Order {
            id: command.id.clone(),
            title: command.title.clone(),
            category: command.category.map(str::to_owned),
        };
        let commands = commands.all().into_iter().filter(|command| {
            !command.hidden && command.id != core_ids::QUICK_SWITCHER && command.is_enabled()
        });
        let commands = commands.map(|command| of_command(&command)).collect();
        let open = self.chats.get().selected.clone();
        self.look(|look, order| {
            let rows = conversation_rows(&look.conversations, look.local.conversations(), order);
            let chats = rows.into_iter().map(|row| {
                let chat = &*row.conversation;
                Chat {
                    id: chat.id.clone(),
                    kind: chat.kind,
                    title: chat.title.clone(),
                    last_activity_at: chat.last_activity_at,
                    archived: row.local.archived,
                    unread: look.conversations.unread(&chat.id),
                    muted: look.is_muted(&chat.id),
                    marked_unread: row.local.marked_unread,
                }
            });
            let spaces = look.spaces.ordered_ids().filter_map(|id| {
                let space = look.spaces.get(id)?;
                let chats = space.categories.iter().flat_map(|category| &category.chats);
                Some(Space {
                    id: id.clone(),
                    name: space.name.clone(),
                    emoji: space.emoji.clone(),
                    hue: space.hue.get(),
                    chats: chats.cloned().collect(),
                })
            });
            Places {
                chats: chats.collect(),
                spaces: spaces.collect(),
                commands,
                open,
            }
        })
    }
}
