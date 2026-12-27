//! What dropping a chat or a tile does to the spaces.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::rc::Rc;

use common::NOW;
use common::app::{app_of, rail};
use serde_json::{Value, json};
use snowdrop_app::Snowdrop;
use snowdrop_core::stores::spaces::SpaceId;
use snowdrop_core::stores::ui::Place;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::ConversationId;
use snowdrop_view::dropped::{Landing, RailDrag, drop_in_category, drop_on_place};
use snowdrop_view::{FolderTile, Marks, SpaceTile, Tile};

fn chat(name: &str) -> ConversationId {
    ConversationId::group(name)
}

/// Work with the chats a, b and c in one category and none in another, Family, and a folder.
fn app() -> Rc<Snowdrop> {
    let space = |id: &str, categories: Value| json!({ "id": id, "name": id, "hue": 1, "muted": false, "categories": categories });
    let category = |id: &str, chats: &[&str]| {
        let chats: Vec<_> = chats.iter().map(|name| chat(name)).collect();
        json!({ "id": id, "name": id, "collapsed": false, "conversationIds": chats })
    };
    let spaces = json!({
        "spaces": {
            "Work": space("Work", json!([category("teams", &["a", "b", "c"]), category("rest", &[])])),
            "Family": space("Family", json!([category("home", &[])])),
            "Inner": space("Inner", json!([category("inner", &[])])),
        },
        "rail": [
            { "type": "space", "id": "Work" },
            { "type": "space", "id": "Family" },
            { "type": "folder", "id": "f", "name": "f", "collapsed": true, "spaceIds": ["Inner"] },
        ],
    });
    app_of(&TestRuntime::starting_at(NOW), &spaces, []).0
}

/// The categories that have chats, by name.
fn filed(app: &Snowdrop) -> Vec<(String, Vec<ConversationId>)> {
    let spaces = app.spaces.get();
    let categories = spaces.data().all().flat_map(|space| &space.categories);
    let holding = categories.filter(|category| !category.chats.is_empty());
    let mut filed: Vec<_> = holding.map(|c| (c.name.clone(), c.chats.clone())).collect();
    filed.sort_by(|(a, _), (b, _)| a.cmp(b));
    filed
}

fn chats(names: &[&str]) -> Vec<ConversationId> {
    names.iter().map(|name| chat(name)).collect()
}

fn told(app: &Snowdrop) -> Vec<String> {
    let ui = app.stores.ui.get();
    ui.toasts()
        .iter()
        .map(|toast| toast.message.clone())
        .collect()
}

#[test]
fn a_chat_goes_to_the_place_and_it_says_so() {
    let app = app();
    drop_on_place(&app, &chat("a"), &Place::Space("Family".into()));
    let after = [
        ("home".to_owned(), chats(&["a"])),
        ("teams".to_owned(), chats(&["b", "c"])),
    ];
    assert_eq!(filed(&app), after);
    drop_on_place(&app, &chat("a"), &Place::Home);
    assert_eq!(filed(&app), after[1..]);
    assert_eq!(told(&app), ["Moved to Family", "Moved back to Home"]);
}

#[test]
fn where_it_is_already_nothing_happens() {
    let app = app();
    let before = filed(&app);
    // It would go to the end of the category.
    drop_on_place(&app, &chat("a"), &Place::Space("Work".into()));
    drop_on_place(&app, &chat("x"), &Place::Home);
    drop_on_place(&app, &chat("a"), &Place::Space("gone".into()));
    assert_eq!(filed(&app), before);
    assert!(told(&app).is_empty());
}

#[test]
fn in_a_category_it_goes_where_the_line_is() {
    let app = app();
    let shown = chats(&["a", "b", "c"]);
    drop_in_category(&app, &chat("a"), &"teams".into(), &shown, 2);
    assert_eq!(filed(&app)[0].1, chats(&["b", "a", "c"]));
    drop_in_category(&app, &chat("a"), &"rest".into(), &[], 0);
    assert_eq!(filed(&app)[0], ("rest".to_owned(), chats(&["a"])));
    drop_in_category(&app, &chat("b"), &"gone".into(), &[], 0);
    assert_eq!(filed(&app)[1].1, chats(&["b", "c"]));
}

fn tiles() -> [Tile; 3] {
    let space = |id: &str| SpaceTile {
        id: SpaceId::from(id),
        name: id.to_owned(),
        emoji: None,
        hue: 1,
        marks: Marks::default(),
    };
    let folder = FolderTile {
        id: "f".into(),
        name: "f".to_owned(),
        hue: None,
        collapsed: true,
        spaces: vec![space("Inner")],
        marks: Marks::default(),
    };
    [
        Tile::Space(space("Work")),
        Tile::Space(space("Family")),
        Tile::Folder(folder),
    ]
}

/// The rail once the tile there landed: its spaces, those in a folder together.
fn landed(from: usize, landing: Landing) -> Vec<String> {
    let app = app();
    let spots = [0.0, 56.0, 112.0].map(|top| (top, 56.0));
    let drag = RailDrag::new(spots.into(), from, from < 2);
    if let Some(action) = drag.land(landing, &tiles()) {
        app.act(action);
    }
    let rail = rail(&app);
    let entries = rail.as_array().unwrap().iter();
    let entries = entries.map(|entry| match entry["spaceIds"].as_array() {
        Some(ids) => {
            let ids: Vec<_> = ids.iter().filter_map(Value::as_str).collect();
            ids.join("+")
        }
        None => entry["id"].as_str().unwrap().to_owned(),
    });
    entries.collect()
}

#[test]
fn a_tile_lands_between_others_or_makes_a_folder_with_one() {
    assert_eq!(landed(0, Landing::At(1)), ["Family", "Work", "Inner"]);
    assert_eq!(landed(2, Landing::At(0)), ["Inner", "Work", "Family"]);
    assert_eq!(landed(0, Landing::At(0)), ["Work", "Family", "Inner"]);
    assert_eq!(landed(0, Landing::In(1)), ["Family+Work", "Inner"]);
    assert_eq!(landed(0, Landing::In(2)), ["Family", "Inner+Work"]);
}
