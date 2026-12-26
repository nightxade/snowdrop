//! The menus are what the TypeScript's are (`native/oracle`), and choosing from them does the same,
//! on the app itself with a backend that only writes down what it is asked.

mod common;

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use common::{NOW, Op, apply, me, place_name};
use futures_util::future::{LocalBoxFuture, ready};
use serde::Deserialize;
use serde_json::{Value, json};
use snowdrop_app::connections::{Connection, Environment, Opened};
use snowdrop_app::{Parts, Snowdrop};
use snowdrop_core::archive::Archive;
use snowdrop_core::backend::Feature;
use snowdrop_core::error::Result;
use snowdrop_core::records::{MemoryRecords, Schema, load};
use snowdrop_core::services::notifications::Desktop;
use snowdrop_core::stores::spaces::{RailEntry, Space, SpaceId, SpacesSchema};
use snowdrop_core::stores::ui::{Modal, Place, ToastKind, Ui};
use snowdrop_core::testing::{FakeBackend, MemoryConfig, TestRuntime};
use snowdrop_domain::conversation::{ConnectionStatus, MuteState};
use snowdrop_history::History;
use snowdrop_view::menu::{
    Choice, Entry, Glyph, category_menu, chat_menu, folder_menu, space_menu,
};

#[derive(Deserialize)]
struct Case {
    input: Run,
    output: Vec<Value>,
}

#[derive(Deserialize)]
struct Run {
    spaces: Value,
    timers: bool,
    blocking: bool,
    setup: Vec<Op>,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Step {
    Pick(Pick),
    Undo,
    Op(Op),
}

/// Whose menu, and which entry at each level, counted as shown. A number beyond wraps around.
#[derive(Deserialize)]
struct Pick {
    owner: usize,
    path: Vec<usize>,
}

struct Fake(Rc<FakeBackend>);

impl Connection for Fake {
    fn kind(&self) -> &'static str {
        "fake"
    }

    fn label(&self) -> &'static str {
        ""
    }

    fn description(&self) -> &'static str {
        ""
    }

    fn open(&self, _: Environment) -> Result<Opened> {
        Ok(Opened {
            backend: Rc::clone(&self.0) as _,
            history: History::in_memory()?,
            after_connect: None,
        })
    }
}

struct Silent;

impl Desktop for Silent {
    fn show(&self, _: &str, _: &str, _: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(ready(true))
    }

    fn close(&self, _: &str) {}
}

fn app_of(time: &TestRuntime, run: &Run) -> (Snowdrop, Rc<FakeBackend>) {
    let features = [
        (run.timers, Feature::ConversationSettings),
        (run.blocking, Feature::Blocking),
    ];
    let features = features.into_iter().filter(|(has, _)| *has);
    let backend = FakeBackend::new(me(), features.map(|(_, feature)| feature));
    let connections: Rc<[Box<dyn Connection>]> = Rc::new([Box::new(Fake(Rc::clone(&backend)))]);
    let parts = Parts {
        archive: |history| Ok(Archive::here(history)),
        ..Parts::new(
            time.runtime.clone(),
            Rc::new(MemoryRecords::default()),
            Rc::new(MemoryConfig::default()),
            connections,
            Rc::new(Silent),
        )
    };
    let app = Snowdrop::new(parts).expect("everything is in place");
    let record = json!({ "v": SpacesSchema.version(), "data": run.spaces });
    let records = MemoryRecords::from([(SpacesSchema.key(), record.to_string().as_str())]);
    app.spaces
        .update(|s| s.replace(load(&records, &SpacesSchema).data));
    app.stores.session.update(|session| {
        session.me = Some(me());
        session.set_link(ConnectionStatus::Online);
        session.mark_synced();
    });
    (app, backend)
}

/// The menus in the oracle's order: chats, spaces with their categories, folders.
fn menus(app: &Snowdrop) -> Vec<(String, Vec<Entry>)> {
    let chats: Vec<_> = {
        let chats = app.stores.conversations.get();
        chats.all().map(|chat| chat.id.clone()).collect()
    };
    let spaces = app.spaces.get().data().clone();
    let mut menus: Vec<_> = chats
        .iter()
        .map(|chat| (chat.to_string(), chat_menu(app, chat)))
        .collect();
    for space in spaces.all() {
        menus.push((space.id.as_str().to_owned(), space_menu(app, &space.id)));
        for category in &space.categories {
            let menu = category_menu(app, &space.id, &category.id);
            menus.push((category.id.as_str().to_owned(), menu));
        }
    }
    for entry in spaces.rail() {
        if let RailEntry::Folder(folder) = entry {
            menus.push((folder.id.as_str().to_owned(), folder_menu(app, &folder.id)));
        }
    }
    menus
}

/// The name lucide gives the icon.
fn icon(glyph: Glyph) -> String {
    match glyph {
        Glyph::Rows => "Rows3".to_owned(),
        other => format!("{other:?}"),
    }
}

/// `[label, icon, flags, entries]`; a line between entries is null.
fn written(entry: &Entry) -> Value {
    match entry {
        Entry::Separator => Value::Null,
        Entry::Item(item) => {
            let flags = [
                (item.danger, "danger"),
                (item.disabled, "disabled"),
                (item.checked == Some(true), "on"),
                (item.checked == Some(false), "off"),
            ];
            let flags = flags.iter().filter(|(is, _)| *is).map(|(_, flag)| *flag);
            let flags = flags.collect::<Vec<_>>().join(" ");
            json!([item.label, item.icon.map(icon), flags, null])
        }
        Entry::Submenu(menu) => {
            let flags = if menu.disabled { "disabled" } else { "" };
            let entries: Vec<_> = menu.entries.iter().map(written).collect();
            json!([menu.label, icon(menu.icon), flags, entries])
        }
    }
}

/// Says what was chosen, and chooses it.
fn choose(app: &Snowdrop, pick: &Pick, asked: &mut Vec<Value>) -> Option<String> {
    let mut menus = menus(app);
    let at = pick.owner % menus.len();
    let (mut name, mut entries) = menus.swap_remove(at);
    for at in &pick.path {
        entries.retain(|entry| *entry != Entry::Separator);
        let at = at % entries.len();
        match entries.swap_remove(at) {
            Entry::Separator => return None,
            Entry::Submenu(menu) => {
                name = format!("{name} > {}", menu.label);
                if menu.disabled {
                    return None;
                }
                entries = menu.entries;
            }
            Entry::Item(item) => {
                if item.disabled {
                    return None;
                }
                match item.choice {
                    Choice::Act(action) => app.act(action),
                    Choice::Copy { text, what } => {
                        app.tell(ToastKind::Success, format!("Copied {what}"));
                        asked.push(json!(["copy", text]));
                    }
                }
                return Some(format!("{name} > {}", item.label));
            }
        }
    }
    None
}

fn undo(app: &Snowdrop) {
    let toast = {
        let ui = app.stores.ui.get();
        let toast = ui.toasts().iter().rfind(|toast| toast.action.is_some());
        toast.cloned()
    };
    if let Some(toast) = toast {
        (toast.action.expect("it has one").run)();
        app.stores.ui.update(|ui| ui.dismiss_toast(toast.id));
    }
}

fn modal(modal: &Modal) -> Value {
    let (kind, props) = match modal {
        Modal::CreateSpace { chats } => ("createSpace", json!({ "conversationIds": chats })),
        Modal::EditSpace(id) => ("editSpace", json!({ "spaceId": id.as_str() })),
        Modal::DeleteSpace(id) => ("deleteSpace", json!({ "spaceId": id.as_str() })),
        Modal::EditFolder(id) => ("editFolder", json!({ "folderId": id.as_str() })),
        Modal::Category { space, category } => {
            let mut props = json!({ "spaceId": space.as_str() });
            if let Some(category) = category {
                props["categoryId"] = json!(category.as_str());
            }
            ("category", props)
        }
        Modal::Block { chat, unblock } => (
            "blockConversation",
            json!({ "conversationId": chat, "unblock": unblock }),
        ),
        _ => panic!("no menu here opens it"),
    };
    json!({ "type": kind, "props": props })
}

fn space(space: &Space) -> Value {
    let categories = space.categories.iter().map(|category| {
        json!({
            "id": category.id.as_str(),
            "name": category.name,
            "collapsed": category.collapsed,
            "conversationIds": category.chats,
        })
    });
    let mut value = json!({
        "id": space.id.as_str(),
        "name": space.name,
        "hue": space.hue.get(),
        "muted": space.muted,
        "categories": categories.collect::<Vec<_>>(),
    });
    if let Some(emoji) = &space.emoji {
        value["emoji"] = json!(emoji);
    }
    value
}

/// New folders are named by the order they were made in: their ids are random.
#[derive(Default)]
struct Names(HashMap<String, String>);

impl Names {
    fn of(&mut self, id: &str) -> String {
        if id == "f1" {
            return id.to_owned();
        }
        let next = format!("new-{}", self.0.len());
        self.0.entry(id.to_owned()).or_insert(next).clone()
    }

    /// The name of a folder, or the id of anything else.
    fn known(&self, id: &str) -> String {
        self.0.get(id).cloned().unwrap_or_else(|| id.to_owned())
    }

    /// A choice, as `owner > entry > entry`.
    fn choice(&mut self, did: &str) -> String {
        match did.split_once(" > ") {
            Some((id, rest)) if id.starts_with("folder") => format!("{} > {rest}", self.of(id)),
            _ => did.to_owned(),
        }
    }

    fn rail(&mut self, rail: &Value) -> Value {
        let mut rail = rail.clone();
        for entry in rail.as_array_mut().expect("a list") {
            if entry["type"] == "folder" {
                entry["id"] = json!(self.of(entry["id"].as_str().expect("an id")));
            }
        }
        rail
    }
}

fn rail(app: &Snowdrop) -> Value {
    let spaces = app.spaces.get();
    let rail = spaces.data().rail().iter().map(|entry| match entry {
        RailEntry::Space(id) => json!({ "type": "space", "id": id.as_str() }),
        RailEntry::Folder(folder) => {
            let mut value = json!({
                "type": "folder",
                "id": folder.id.as_str(),
                "name": folder.name,
                "collapsed": folder.collapsed,
                "spaceIds": folder.spaces.iter().map(SpaceId::as_str).collect::<Vec<_>>(),
            });
            if let Some(hue) = folder.hue {
                value["hue"] = json!(hue.get());
            }
            value
        }
    });
    rail.collect()
}

/// What the user has set for each chat, without what is as it always is.
fn chats(app: &Snowdrop) -> Vec<(String, [bool; 3], MuteState)> {
    let local = app.stores.local.get();
    let mut chats: Vec<_> = local
        .conversations()
        .iter()
        .map(|(id, c)| {
            let flags = [c.pinned, c.archived, c.marked_unread];
            (id.to_string(), flags, c.muted)
        })
        .collect();
    chats.retain(|(_, flags, muted)| *flags != [false; 3] || *muted != MuteState::Unmuted);
    chats.sort_by(|(a, ..), (b, ..)| a.cmp(b));
    chats
}

fn chats_of(expected: &Value) -> Vec<(String, [bool; 3], MuteState)> {
    let mut chats: Vec<_> = expected
        .as_object()
        .expect("an object")
        .iter()
        .map(|(id, c)| {
            let flag = |name: &str| c[name].as_bool().unwrap_or(false);
            let muted = serde_json::from_value(c["muted"].clone()).expect("a mute");
            let flags = [flag("pinned"), flag("archived"), flag("markedUnread")];
            (id.clone(), flags, muted)
        })
        .collect();
    chats.retain(|(_, flags, muted)| *flags != [false; 3] || *muted != MuteState::Unmuted);
    chats.sort_by(|(a, ..), (b, ..)| a.cmp(b));
    chats
}

/// Where the user is, what is open and what they are told.
fn on_screen(app: &Snowdrop) -> [(&'static str, Value); 4] {
    let ui = app.stores.ui.get();
    let spaces = app.spaces.get();
    let places = spaces.data().ordered_ids().cloned().map(Place::Space);
    let open: serde_json::Map<_, _> = std::iter::once(Place::Home)
        .chain(places)
        .filter_map(|p| Some((place_name(&p).to_owned(), json!(ui.open_in(&p)?))))
        .collect();
    let toasts = ui.toasts().iter().map(|toast| {
        let kind = match toast.kind {
            ToastKind::Info => "info",
            ToastKind::Success => "success",
            ToastKind::Error => "error",
        };
        let action = toast.action.as_ref().map(|action| &action.label);
        json!([kind, toast.message, action])
    });
    [
        ("place", json!(place_name(ui.place()))),
        ("open", open.into()),
        ("toasts", toasts.collect()),
        ("modal", json!(ui.modal().map(modal))),
    ]
}

#[test]
fn the_menus_are_and_do_what_the_typescript_ones_do() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/menus.json");
    let json = std::fs::read_to_string(file).expect("a golden file");
    let cases: Vec<Case> = serde_json::from_str(&json).expect("a golden file in this shape");
    assert!(!cases.is_empty());
    for (at, Case { input, output }) in cases.into_iter().enumerate() {
        let mut time = TestRuntime::starting_at(NOW);
        let (app, backend) = app_of(&time, &input);
        for op in input.setup {
            apply(&app.stores, &app.spaces, op);
        }
        let mut before: HashMap<String, Value> = HashMap::new();
        let (mut ours, mut theirs) = (Names::default(), Names::default());
        let steps = std::iter::once(None).chain(input.steps.into_iter().map(Some));
        for (n, (step, expected)) in steps.zip(output).enumerate() {
            let mut asked = Vec::new();
            let mut did = None;
            match step {
                None => {}
                Some(Step::Pick(pick)) => did = choose(&app, &pick, &mut asked),
                Some(Step::Undo) => undo(&app),
                Some(Step::Op(op)) => apply(&app.stores, &app.spaces, op),
            }
            time.settle();
            let place = |part: &str| format!("case {at}, step {n} ({did:?}), {part}");

            // A folder made here has another id there.
            let rail = ours.rail(&rail(&app));
            assert_eq!(rail, theirs.rail(&expected["rail"]), "{}", place("rail"));
            assert_eq!(
                chats(&app),
                chats_of(&expected["chats"]),
                "{}",
                place("chats")
            );

            for call in backend.take_asked() {
                if let Some(timer) = call.strip_prefix("timer ") {
                    let (chat, seconds) = timer.split_once(' ').expect("a chat and a time");
                    let seconds: u32 = seconds.parse().expect("a number");
                    asked.push(json!(["timer", chat, seconds]));
                }
            }
            assert_eq!(
                did.as_deref().map(|did| ours.choice(did)),
                expected["did"].as_str().map(|did| theirs.choice(did)),
                "{}",
                place("did")
            );
            assert_eq!(json!(asked), expected["asked"], "{}", place("asked"));

            let now = menus(&app).into_iter().map(|(owner, entries)| {
                let entries: Vec<_> = entries.iter().map(written).collect();
                (ours.known(&owner), json!(entries))
            });
            let mut changed: Vec<_> = Vec::new();
            for (owner, entries) in now {
                if before.get(&owner) != Some(&entries) {
                    before.insert(owner.clone(), entries.clone());
                    changed.push(json!([owner, entries]));
                }
            }
            let expected_menus = expected["menus"].as_array().expect("a list");
            let expected_menus: Vec<_> = expected_menus
                .iter()
                .map(|menu| {
                    let owner = menu[0].as_str().expect("an id");
                    json!([theirs.known(owner), menu[1]])
                })
                .collect();
            assert_eq!(changed, expected_menus, "{}", place("menus"));

            let spaces: Vec<_> = app.spaces.get().data().all().map(space).collect();
            assert_eq!(json!(spaces), expected["spaces"], "{}", place("spaces"));
            for (part, now) in on_screen(&app) {
                assert_eq!(now, expected[part], "{}", place(part));
            }
            app.stores.ui.update(Ui::close_modal);
        }
    }
}
