//! Spaces, against what the TypeScript store does.

mod common;

use std::cell::Cell;
use std::rc::Rc;

use serde::Deserialize;
use snowdrop_core::records::{MemoryRecords, Schema, encode, load};
use snowdrop_core::stores::spaces::{
    CategoryId, FolderId, HomeSection, Position, RailEntry, RailRef, SpaceId, SpaceInput,
    SpacePatch, SpaceSeed, Spaces, SpacesData, SpacesSchema,
};
use snowdrop_domain::{ConversationId, ConversationKind};

#[derive(Debug, Deserialize)]
struct Patch {
    name: Option<String>,
    emoji: Option<String>,
    hue: Option<f64>,
    muted: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeedCategory {
    name: String,
    conversation_ids: Vec<ConversationId>,
}

#[derive(Debug, Deserialize)]
struct Seed {
    name: String,
    emoji: String,
    categories: Vec<SeedCategory>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
struct Ref {
    folder: bool,
    n: usize,
}

/// Which space, category or folder is meant is "the nth there is", as the recording picks it.
#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Op {
    Create {
        name: String,
        emoji: Option<String>,
        hue: Option<f64>,
        chats: Vec<ConversationId>,
    },
    Update {
        space: usize,
        patch: Patch,
    },
    Delete {
        space: usize,
    },
    Assign {
        chat: ConversationId,
        space: usize,
        category: Option<usize>,
    },
    Unassign {
        chat: ConversationId,
    },
    Move {
        chat: ConversationId,
        category: usize,
        index: usize,
    },
    AddCategory {
        space: usize,
        name: String,
    },
    RenameCategory {
        space: usize,
        category: usize,
        name: String,
    },
    RemoveCategory {
        space: usize,
        category: usize,
    },
    ToggleCategory {
        space: usize,
        category: usize,
    },
    MoveRail {
        from: usize,
        to: usize,
    },
    Folder {
        target: usize,
        dragged: usize,
        name: Option<String>,
    },
    Unfolder {
        space: usize,
    },
    ToggleFolder {
        folder: usize,
    },
    RenameFolder {
        folder: usize,
        name: String,
    },
    FolderHue {
        folder: usize,
        hue: Option<f64>,
    },
    Dissolve {
        folder: usize,
    },
    Place {
        entry: Ref,
        target: Ref,
        after: bool,
    },
    MoveCategory {
        space: usize,
        category: usize,
        index: usize,
    },
    ToggleHome {
        section: HomeSection,
    },
    Seed {
        seeds: Vec<Seed>,
    },
}

fn nth<T>(mut items: Vec<T>, n: usize) -> Option<T> {
    let len = items.len().max(1);
    (n % len < items.len()).then(|| items.swap_remove(n % len))
}

fn space_at(s: &Spaces, n: usize) -> SpaceId {
    nth(s.data().all().map(|s| s.id.clone()).collect(), n).unwrap_or_else(|| "none".into())
}

fn category_at(s: &Spaces, n: usize) -> CategoryId {
    let all = s.data().all().flat_map(|s| &s.categories);
    nth(all.map(|c| c.id.clone()).collect(), n).unwrap_or_else(|| "none".into())
}

fn own_category(s: &Spaces, space: &SpaceId, n: usize) -> CategoryId {
    let own = s.data().get(space).map(|s| &s.categories);
    let ids = own.into_iter().flatten().map(|c| c.id.clone()).collect();
    nth(ids, n).unwrap_or_else(|| "none".into())
}

fn folder_at(s: &Spaces, n: usize) -> FolderId {
    let folders = s.data().rail().iter().filter_map(|e| match e {
        RailEntry::Folder(f) => Some(f.id.clone()),
        RailEntry::Space(_) => None,
    });
    nth(folders.collect(), n).unwrap_or_else(|| "none".into())
}

fn rail_ref(s: &Spaces, r: Ref) -> RailRef {
    if r.folder {
        RailRef::Folder(folder_at(s, r.n))
    } else {
        RailRef::Space(space_at(s, r.n))
    }
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(untagged)]
enum Answer {
    Id(String),
    Done(bool),
}

#[allow(clippy::too_many_lines, reason = "one arm per operation")]
fn apply(s: &mut Spaces, op: &Op) -> Option<Answer> {
    match op {
        Op::Create {
            name,
            emoji,
            hue,
            chats,
        } => {
            let id = s.create_space(&SpaceInput {
                name,
                emoji: emoji.as_deref(),
                hue: *hue,
                chats,
            });
            return Some(Answer::Id(id.as_str().to_owned()));
        }
        Op::Update { space, patch } => s.update_space(
            &space_at(s, *space),
            &SpacePatch {
                name: patch.name.as_deref(),
                emoji: patch.emoji.as_deref(),
                hue: patch.hue,
                muted: patch.muted,
            },
        ),
        Op::Delete { space } => s.delete_space(&space_at(s, *space)),
        Op::Assign {
            chat,
            space,
            category,
        } => {
            let space = space_at(s, *space);
            let category = category.map(|n| own_category(s, &space, n));
            s.assign(chat, &space, category.as_ref());
        }
        Op::Unassign { chat } => s.unassign(chat),
        Op::Move {
            chat,
            category,
            index,
        } => s.move_chat(chat, &category_at(s, *category), *index),
        Op::AddCategory { space, name } => {
            let id = s.add_category(&space_at(s, *space), name);
            return id.map(|id| Answer::Id(id.as_str().to_owned()));
        }
        Op::RenameCategory {
            space,
            category,
            name,
        } => {
            let space = space_at(s, *space);
            s.rename_category(&space, &own_category(s, &space, *category), name);
        }
        Op::RemoveCategory { space, category } => {
            let space = space_at(s, *space);
            let category = own_category(s, &space, *category);
            return Some(Answer::Done(s.remove_category(&space, &category)));
        }
        Op::ToggleCategory { space, category } => {
            let space = space_at(s, *space);
            s.toggle_category(&space, &own_category(s, &space, *category));
        }
        Op::MoveRail { from, to } => s.move_rail_entry(*from, *to),
        Op::Folder {
            target,
            dragged,
            name,
        } => {
            let (target, dragged) = (space_at(s, *target), space_at(s, *dragged));
            let id = s.create_folder(&target, &dragged, name.as_deref());
            return id.map(|id| Answer::Id(id.as_str().to_owned()));
        }
        Op::Unfolder { space } => s.remove_from_folder(&space_at(s, *space)),
        Op::ToggleFolder { folder } => s.toggle_folder(&folder_at(s, *folder)),
        Op::RenameFolder { folder, name } => s.rename_folder(&folder_at(s, *folder), name),
        Op::FolderHue { folder, hue } => s.set_folder_hue(&folder_at(s, *folder), *hue),
        Op::Dissolve { folder } => s.dissolve_folder(&folder_at(s, *folder)),
        Op::Place {
            entry,
            target,
            after,
        } => {
            let position = if *after {
                Position::After
            } else {
                Position::Before
            };
            s.place_rail_entry(&rail_ref(s, *entry), &rail_ref(s, *target), position);
        }
        Op::MoveCategory {
            space,
            category,
            index,
        } => {
            let space = space_at(s, *space);
            s.move_category(&space, &own_category(s, &space, *category), *index);
        }
        Op::ToggleHome { section } => s.toggle_home_section(*section),
        Op::Seed { seeds } => {
            let seeds: Vec<SpaceSeed> = seeds
                .iter()
                .map(|seed| SpaceSeed {
                    name: seed.name.clone(),
                    emoji: Some(seed.emoji.clone()),
                    categories: seed
                        .categories
                        .iter()
                        .map(|c| (c.name.clone(), c.conversation_ids.clone()))
                        .collect(),
                })
                .collect();
            s.seed_defaults(&seeds);
        }
    }
    None
}

fn counted(suffix: &'static str) -> Spaces {
    let n = Rc::new(Cell::new(0));
    Spaces::new(
        SpacesData::default(),
        Box::new(move |prefix| {
            n.set(n.get() + 1);
            format!("{prefix}-{}{suffix}", n.get())
        }),
    )
}

#[derive(Debug, PartialEq, Deserialize)]
struct After {
    answer: Option<Answer>,
    written: String,
    order: Vec<String>,
    chats: Vec<(Option<String>, bool, bool)>,
}

fn after(s: &Spaces, answer: Option<Answer>) -> After {
    let data = s.data();
    After {
        answer,
        written: encode(&SpacesSchema, data),
        order: data
            .ordered_ids()
            .map(|id| id.as_str().to_owned())
            .collect(),
        chats: ["group:a", "group:b", "group:c", "dm:d"]
            .iter()
            .map(|id| {
                let chat = ConversationId::parse(id).expect("an id");
                (
                    data.space_of(&chat).map(|s| s.id.as_str().to_owned()),
                    data.in_muted_space(&chat),
                    data.is_in_home(&chat, ConversationKind::Group),
                )
            })
            .collect(),
    }
}

#[test]
fn spaces_change_and_are_written_as_the_typescript_does() {
    common::replay("stores_spaces", |run: &Vec<Op>| {
        let mut spaces = counted("");
        run.iter()
            .map(|op| {
                let answer = apply(&mut spaces, op);
                after(&spaces, answer)
            })
            .collect::<Vec<_>>()
    });
}

fn read(raw: &str) -> SpacesData {
    let records = MemoryRecords::from([(SpacesSchema.key(), raw)]);
    load(&records, &SpacesSchema).data
}

#[test]
fn spaces_merge_as_the_typescript_does() {
    common::replay("stores_spaces_merge", |pair: &[String; 2]| {
        let [existing, incoming] = pair;
        encode(
            &SpacesSchema,
            &SpacesData::merge(&read(existing), &read(incoming)),
        )
    });
}

#[test]
fn stored_spaces_load_as_the_typescript_does() {
    common::replay("stores_spaces_load", |raw: &String| {
        encode(&SpacesSchema, &read(raw))
    });
}

#[test]
fn direct_chats_show_in_home_even_when_filed() {
    let mut spaces = counted("");
    let chat = ConversationId::group("x");
    spaces.create_space(&SpaceInput {
        name: "A",
        chats: std::slice::from_ref(&chat),
        ..SpaceInput::default()
    });
    assert!(spaces.data().is_in_home(&chat, ConversationKind::Direct));
    assert!(!spaces.data().is_in_home(&chat, ConversationKind::Group));
}

#[test]
fn debug_output_names_nothing() {
    let mut spaces = counted("");
    spaces.create_space(&SpaceInput {
        name: "Secret club",
        ..SpaceInput::default()
    });
    let written = format!("{spaces:?} {:?}", spaces.data());
    assert!(!written.contains("Secret"), "{written}");
}
