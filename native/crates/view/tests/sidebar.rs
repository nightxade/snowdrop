//! The rail and the sidebar show what the TypeScript's components do (`native/oracle`), through the
//! same changes.

mod common;

use std::path::Path;
use std::rc::Rc;

use common::{NOW, Op, apply, me, place_name};
use serde::Deserialize;
use serde_json::{Value, json};
use snowdrop_core::Store;
use snowdrop_core::records::{MemoryRecords, Schema, load};
use snowdrop_core::services::Stores;
use snowdrop_core::stores::spaces::{HomeSection, Spaces, SpacesSchema};
use snowdrop_core::stores::ui::Place;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::conversation::ConnectionStatus;
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_view::{ChatRow, Face, Overview, SectionId, Shape, SpaceTile, Tile};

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
        ..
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
            session.me = Some(me());
            session.set_link(ConnectionStatus::Online);
            if input.ready {
                session.mark_synced();
            }
        });
        let order = TitleOrder::new("en-GB").expect("a locale");
        let overview = Overview::new(
            time.runtime.clone(),
            &stores,
            &spaces,
            Rc::new(order),
            false,
        );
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
