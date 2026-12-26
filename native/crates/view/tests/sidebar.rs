//! The rail and the sidebar show what the TypeScript's components do (`native/oracle`), through the
//! same changes.

use std::path::Path;
use std::rc::Rc;

use serde::Deserialize;
use serde_json::{Value, json};
use snowdrop_core::Store;
use snowdrop_core::records::{MemoryRecords, Schema, load};
use snowdrop_core::services::Stores;
use snowdrop_core::stores::conversations::Unread;
use snowdrop_core::stores::session::HistoryImport;
use snowdrop_core::stores::spaces::{HomeSection, SpacePatch, Spaces, SpacesSchema};
use snowdrop_core::stores::ui::Place;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{ConnectionStatus, Conversation, MuteState};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_domain::{ContactId, ConversationId, Message};
use snowdrop_view::{ChatRow, Face, Overview, SectionId, Shape, SpaceTile, Tile};

const NOW: Millis = 1000;

#[derive(Deserialize)]
struct Case {
    input: Run,
    output: Vec<Value>,
}

#[derive(Deserialize)]
struct Run {
    spaces: Value,
    split: bool,
    ready: bool,
    steps: Vec<Op>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Op {
    Chats {
        chats: Vec<Conversation>,
    },
    Remove {
        chat: ConversationId,
    },
    Bump {
        chat: ConversationId,
        at: Millis,
    },
    Unread {
        chat: ConversationId,
        count: u32,
        mentions: u32,
    },
    Latest {
        message: Box<Message>,
    },
    Pinned {
        chat: ConversationId,
        on: bool,
    },
    Archived {
        chat: ConversationId,
        on: bool,
    },
    Unarchive {
        chat: ConversationId,
    },
    Marked {
        chat: ConversationId,
        on: bool,
    },
    Mute {
        chat: ConversationId,
        on: bool,
    },
    Timed {
        chat: ConversationId,
        until: Millis,
    },
    Accept {
        chat: ConversationId,
    },
    Contacts {
        contacts: Vec<Contact>,
    },
    Typing {
        chat: ConversationId,
        who: ContactId,
        on: bool,
    },
    Select {
        chat: ConversationId,
    },
    Place {
        space: String,
    },
    CatchingUp {
        on: bool,
    },
    Released {
        chat: ConversationId,
    },
    Synced,
    Link {
        link: ConnectionStatus,
    },
    Import {
        on: bool,
        percent: u8,
    },
    SpaceMuted {
        space: String,
        on: bool,
    },
}

fn apply(stores: &Stores, spaces: &Store<Spaces>, op: Op) {
    let Stores {
        conversations,
        local,
        session,
        ui,
        ..
    } = stores;
    match op {
        Op::Chats { chats } => conversations.update(|c| c.upsert_many(chats)),
        Op::Remove { chat } => conversations.update(|c| c.remove_many(&[chat])),
        Op::Bump { chat, at } => conversations.update(|c| c.bump_activity(&chat, at)),
        Op::Unread {
            chat,
            count,
            mentions,
        } => {
            conversations.update(|c| c.set_unread(&chat, Unread { count, mentions }));
        }
        Op::Latest { message } => conversations.update(|c| c.note_latest(Rc::new(*message))),
        Op::Pinned { chat, on } => local.update(|l| l.set_pinned(&chat, on)),
        Op::Archived { chat, on } => local.update(|l| l.set_archived(&chat, on)),
        Op::Unarchive { chat } => local.update(|l| l.unarchive(&chat)),
        Op::Marked { chat, on } => local.update(|l| l.set_marked_unread(&chat, on)),
        Op::Mute { chat, on } => {
            let muted = if on {
                MuteState::Forever
            } else {
                MuteState::Unmuted
            };
            local.update(|l| l.set_muted(&chat, muted));
        }
        Op::Timed { chat, until } => {
            local.update(|l| l.set_muted(&chat, MuteState::Until(until)));
        }
        Op::Accept { chat } => local.update(|l| l.mark_accepted(&chat, 1)),
        Op::Contacts { contacts } => stores.contacts.update(|c| c.upsert_many(contacts)),
        Op::Typing { chat, who, on } => stores.typing.update(|t| t.set(&chat, &who, on, NOW)),
        Op::Select { chat } => ui.update(|ui| ui.select_conversation(&chat, None)),
        Op::Place { space } => ui.update(|ui| ui.select_place(place(&space))),
        Op::CatchingUp { on } => session.update(|s| s.set_catching_up(on)),
        Op::Released { chat } => session.update(|s| s.release_held([chat])),
        Op::Synced => session.update(snowdrop_core::stores::session::Session::mark_synced),
        Op::Link { link } => session.update(|s| s.set_link(link)),
        Op::Import { on, percent } => {
            let import = HistoryImport::Importing {
                percent,
                imported: 0,
            };
            let import = if on { import } else { HistoryImport::Idle };
            session.update(|s| s.history_import = import);
        }
        Op::SpaceMuted { space, on } => {
            let patch = SpacePatch {
                muted: Some(on),
                ..SpacePatch::default()
            };
            spaces.update(|s| s.update_space(&space.into(), &patch));
        }
    }
}

fn place(space: &str) -> Place {
    match space {
        "home" => Place::Home,
        id => Place::Space(id.into()),
    }
}

fn place_name(place: &Place) -> &str {
    match place {
        Place::Home => "home",
        Place::Space(id) => id.as_str(),
    }
}

fn row(row: &ChatRow) -> Value {
    let flags = [
        (row.unread, "unread"),
        (row.muted, "muted"),
        (row.pinned, "pinned"),
        (row.request == MessageRequestState::Request, "request"),
        (row.request == MessageRequestState::Blocked, "blocked"),
        (row.typing, "typing"),
    ];
    let flags: Vec<_> = flags
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, f)| *f)
        .collect();
    let Face {
        initials,
        color,
        shape,
    } = &row.face;
    let shape = match shape {
        Shape::Circle => "circle",
        Shape::Rounded => "rounded",
    };
    json!([
        row.chat,
        row.label(),
        flags.join(" "),
        row.line,
        initials,
        color,
        shape
    ])
}

fn tiles(overview: &Overview) -> Vec<Value> {
    let rail = overview.rail.get();
    let space = |tile: &SpaceTile| {
        let open = rail.place == Place::Space(tile.id.clone());
        let id = format!("space:{}", tile.id.as_str());
        json!([id, tile.marks.label(&tile.name), open, tile.face()])
    };
    let mut tiles = Vec::new();
    for tile in &rail.tiles {
        match tile {
            Tile::Space(tile) => tiles.push(space(tile)),
            Tile::Folder(folder) => {
                let id = format!("folder:{}", folder.id.as_str());
                let open = folder.collapsed && folder.holds(&rail.place);
                let faces: String = if folder.collapsed {
                    folder.spaces.iter().map(SpaceTile::small_face).collect()
                } else {
                    String::new()
                };
                tiles.push(json!([id, folder.label(), open, faces]));
                if !folder.collapsed {
                    tiles.extend(folder.spaces.iter().map(space));
                }
            }
        }
    }
    tiles
}

fn shown(overview: &Overview, stores: &Stores) -> Value {
    let (chats, home, account) = (
        overview.chats.get(),
        overview.rail.get().home,
        overview.account.get(),
    );
    let sections = chats.sections.iter().map(|section| {
        let id = match &section.id {
            SectionId::Home(HomeSection::Conversations) => "conversations",
            SectionId::Home(HomeSection::Direct) => "direct",
            SectionId::Home(HomeSection::Groups) => "groups",
            SectionId::Category(id) => id.as_str(),
        };
        let ids: Vec<_> = section.rows.iter().map(|row| &row.chat).collect();
        json!({ "id": id, "title": section.title, "collapsed": section.collapsed, "ids": ids })
    });
    let rows = stores.conversations.get();
    let rows = rows.all().filter_map(|chat| overview.row(&chat.id));
    let step = |forward| {
        let next = overview.next_in_list(forward)?;
        Some(json!([place_name(&chats.place), next]))
    };
    let jump = |forward| {
        let (place, next) = overview.next_unread(forward)?;
        Some(json!([place_name(&place), next]))
    };
    json!({
        "sections": sections.collect::<Vec<_>>(),
        "archived": chats.archived,
        "busy": chats.busy,
        "home": { "hasUnread": home.unread, "mentions": home.mentions },
        "order": chats.order().collect::<Vec<_>>(),
        "rows": rows.map(|r| row(&r)).collect::<Vec<_>>(),
        "tiles": tiles(overview),
        "panel": {
            "texts": [account.name, account.line],
            "progress": account.importing.map(|percent| percent.to_string()),
        },
        "steps": [step(true), step(false)],
        "jumps": [jump(true), jump(false)],
    })
}

#[test]
fn the_sidebar_shows_what_the_typescript_one_does() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/sidebar.json");
    let json = std::fs::read_to_string(file).expect("a golden file");
    let cases: Vec<Case> = serde_json::from_str(&json).expect("a golden file in this shape");
    assert!(!cases.is_empty());
    for (at, Case { input, output }) in cases.into_iter().enumerate() {
        let mut time = TestRuntime::starting_at(NOW);
        let record = json!({ "v": SpacesSchema.version(), "data": input.spaces });
        let records = MemoryRecords::from([(SpacesSchema.key(), record.to_string().as_str())]);
        let spaces = load(&records, &SpacesSchema).data;
        let spaces = Store::new(Spaces::new(spaces, Box::new(str::to_owned)));
        let stores = Stores::default();
        stores
            .settings
            .update(|s| s.appearance.split_home_by_type = input.split);
        stores.session.update(|session| {
            session.me = Some(Contact {
                id: "me".into(),
                name: "Sam Park".to_owned(),
                color: "var(--snowdrop-avatar-3)".to_owned(),
                ..Contact::default()
            });
            session.set_link(ConnectionStatus::Online);
            if input.ready {
                session.mark_synced();
            }
        });
        let order = TitleOrder::new("en-GB").expect("a locale");
        let overview = Overview::new(time.runtime.clone(), &stores, &spaces, order, false);
        for (n, (op, expected)) in input.steps.into_iter().zip(output).enumerate() {
            let done = format!("{op:?}");
            apply(&stores, &spaces, op);
            time.settle();
            let shown = shown(&overview, &stores);
            for shown in overview.chats.get().sections.iter().flat_map(|s| &s.rows) {
                let now = overview.row(&shown.chat);
                assert!(
                    now.as_ref() == Some(shown),
                    "case {at}, step {n}: a row is old"
                );
            }
            let expected = expected.as_object().expect("an object");
            for (part, expected) in expected {
                let expected = match part.as_str() {
                    // The list only says how many.
                    "archived" => json!(expected.as_array().map(Vec::len)),
                    _ => expected.clone(),
                };
                assert_eq!(shown[part], expected, "case {at}, step {n}, {part}: {done}");
            }
        }
    }
}
