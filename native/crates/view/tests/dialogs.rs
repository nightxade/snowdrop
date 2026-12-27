//! The dialogs say and do what the TypeScript's do (`native/oracle`), through the same steps.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use common::app::{app_of, rail, space};
use common::{NOW, Op, apply, place_name};
use serde::Deserialize;
use serde_json::{Value, json};
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::Feature;
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::stores::spaces::Hue;
use snowdrop_core::stores::ui::{Modal, Place};
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::ConversationId;
use snowdrop_view::Overview;
use snowdrop_view::dialog::{
    CategoryDialog, Checklist, Choice, EMOJI, FolderDialog, Question, SpaceDialog, answer,
};

#[derive(Deserialize)]
struct Case {
    input: Run,
    output: Vec<Value>,
}

#[derive(Deserialize)]
struct Run {
    spaces: Value,
    setup: Vec<Op>,
    dialog: Asked,
    works: bool,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Asked {
    Create(Vec<ConversationId>),
    Edit(String),
    Delete(String),
    Folder(String),
    Category(String, Option<String>),
    Block(ConversationId, bool),
}

/// A place in a list counts round again beyond its end.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Step {
    Name(String),
    Emoji(usize),
    Hue(usize),
    Query(String),
    Tick(usize),
    Remove(usize),
    Op(Op),
    Confirm,
    Cancel,
}

enum Dialog {
    Space(Box<SpaceDialog>, String),
    Folder(FolderDialog),
    Category(CategoryDialog),
    /// With why it could not be done.
    Question(Modal, String),
}

impl Dialog {
    fn open(app: &Snowdrop, asked: Asked) -> Option<Self> {
        Some(match asked {
            Asked::Create(chats) => {
                Self::Space(SpaceDialog::create(app, &chats).into(), String::new())
            }
            Asked::Edit(id) => {
                let dialog = SpaceDialog::edit(app, &id.as_str().into())?;
                Self::Space(dialog.into(), String::new())
            }
            Asked::Folder(id) => Self::Folder(FolderDialog::new(app, &id.as_str().into())?),
            Asked::Category(space, category) => {
                let category = category.map(|id| id.as_str().into());
                let space = space.as_str().into();
                Self::Category(CategoryDialog::new(app, &space, category.as_ref()))
            }
            Asked::Delete(id) => {
                Self::Question(Modal::DeleteSpace(id.as_str().into()), String::new())
            }
            Asked::Block(chat, unblock) => {
                Self::Question(Modal::Block { chat, unblock }, String::new())
            }
        })
    }

    /// Whether it closes.
    fn confirm(&mut self, app: &Rc<Snowdrop>, time: &mut TestRuntime) -> bool {
        let ready = match self {
            Self::Space(dialog, _) => dialog.is_ready(),
            Self::Folder(dialog) => dialog.is_ready(),
            Self::Category(dialog) => dialog.is_ready(),
            Self::Question(modal, _) => Question::of(app, modal).is_some_and(|q| !q.refused),
        };
        if !ready {
            return false;
        }
        match self {
            Self::Space(dialog, _) => dialog.save(app),
            Self::Folder(dialog) => dialog.save(app),
            Self::Category(dialog) => dialog.save(app),
            Self::Question(modal, error) => {
                if let Err(why) = time.block_on(answer(Rc::clone(app), modal.clone(), Vec::new())) {
                    *error = why;
                    return false;
                }
            }
        }
        true
    }

    fn change(&mut self, overview: &Overview, step: Step) {
        let hue = |at: usize| Hue::new(f64::from(u8::try_from(at % 12 + 1).unwrap()));
        match (self, step) {
            (Self::Space(dialog, _), Step::Name(name)) => dialog.draft.name = name,
            (Self::Folder(dialog), Step::Name(name)) => dialog.name = name,
            (Self::Category(dialog), Step::Name(name)) => dialog.name = name,
            (Self::Space(dialog, _), Step::Emoji(at)) => {
                EMOJI[at % EMOJI.len()].clone_into(&mut dialog.draft.emoji);
            }
            (Self::Space(dialog, _), Step::Hue(at)) => dialog.draft.hue = hue(at),
            (Self::Folder(dialog), Step::Hue(at)) => {
                dialog.hue = (at % 13).checked_sub(1).map(hue);
            }
            (Self::Space(_, query), Step::Query(to)) => *query = to,
            (Self::Space(dialog, query), Step::Tick(at)) => {
                let list = dialog.checklist(overview, query);
                let rows: Vec<_> = list.suggested.iter().chain(&list.all).collect();
                if !rows.is_empty() {
                    let row = rows[at % rows.len()];
                    dialog.pick(&row.chat, !row.picked);
                }
            }
            (Self::Space(dialog, query), Step::Remove(at)) => {
                let picked = dialog.checklist(overview, query).picked;
                if !picked.is_empty() {
                    dialog.pick(&picked[at % picked.len()].0, false);
                }
            }
            _ => {}
        }
    }

    fn look(&self, app: &Snowdrop, overview: &Overview) -> Option<Value> {
        let colour = |hue: Hue| format!("Colour {}", hue.get());
        let mut look = json!({
            "role": "dialog", "description": null, "name": null, "emoji": null, "hue": null,
            "counted": null, "chips": [], "lists": [], "error": null, "focus": "input",
        });
        let mut set = |values: Value| {
            let Value::Object(values) = values else {
                panic!("an object")
            };
            look.as_object_mut().unwrap().extend(values);
        };
        let buttons = |confirm: &str, ready: bool| json!([["Cancel", false], [confirm, !ready]]);
        match self {
            Self::Space(dialog, query) => {
                let list = dialog.checklist(overview, query);
                let emoji = EMOJI.iter().find(|e| **e == dialog.draft.emoji);
                let names = list
                    .picked
                    .iter()
                    .map(|(_, title)| format!("Remove {title}"));
                set(json!({
                    "title": dialog.title(),
                    "description": dialog.description(),
                    "name": dialog.draft.name,
                    "emoji": emoji.map(|e| if e.is_empty() { "Initials" } else { e }),
                    "hue": colour(dialog.draft.hue),
                    "counted": format!("{} selected", dialog.draft.chats.len()),
                    "chips": names.collect::<Vec<_>>(),
                    "lists": lists(&list, query),
                    "buttons": buttons(&dialog.confirm(), dialog.is_ready()),
                }));
            }
            Self::Folder(dialog) => set(json!({
                "title": "Edit folder",
                "name": dialog.name,
                "hue": dialog.hue.map_or("No colour".to_owned(), colour),
                "buttons": buttons("Save", dialog.is_ready()),
            })),
            Self::Category(dialog) => set(json!({
                "title": dialog.title(),
                "description": dialog.description(),
                "name": dialog.name,
                "buttons": buttons(dialog.confirm(), dialog.is_ready()),
            })),
            Self::Question(modal, error) => {
                let question = Question::of(app, modal)?;
                let role = if question.danger {
                    "alertdialog"
                } else {
                    "dialog"
                };
                let focus = if question.danger {
                    "Cancel"
                } else {
                    question.confirm
                };
                set(json!({
                    "role": role,
                    "title": question.title,
                    "description": question.body,
                    "buttons": buttons(question.confirm, !question.refused),
                    "error": error,
                    "focus": focus,
                }));
            }
        }
        Some(look)
    }
}

/// `[name, heading, rows]` of each list; a row is `[picked, title, about]`.
fn lists(list: &Checklist, query: &str) -> Vec<Value> {
    let rows = |choices: &[Choice]| -> Vec<Value> {
        let row = |c: &Choice| json!([c.picked, c.title, c.about]);
        choices.iter().map(row).collect()
    };
    let suggests = !list.suggested.is_empty();
    let name = if query.trim().is_empty() {
        "All conversations"
    } else {
        "Results"
    };
    let mut all = rows(&list.all);
    if all.is_empty() {
        all.push(json!(Checklist::nothing(query)));
    }
    let heading = suggests.then_some("All conversations");
    let mut lists = Vec::new();
    if suggests {
        lists.push(json!(["Suggested", list.because, rows(&list.suggested)]));
    }
    lists.push(json!([name, heading, all]));
    lists
}

/// What was made here has other ids there: they are named by the order they turn up in.
#[derive(Default)]
struct Names(HashMap<String, String>);

impl Names {
    fn in_place_of(&mut self, given: &str, value: &Value) -> Value {
        match value {
            Value::String(id) if is_made(id) && !given.contains(&format!("\"{id}\"")) => {
                let next = format!("new-{}", self.0.len());
                json!(self.0.entry(id.clone()).or_insert(next))
            }
            Value::Array(items) => {
                let items = items.iter().map(|item| self.in_place_of(given, item));
                items.collect()
            }
            Value::Object(fields) => {
                let fields = fields.iter().map(|(name, value)| {
                    let name = self.in_place_of(given, &json!(name));
                    let name = name.as_str().unwrap().to_owned();
                    (name, self.in_place_of(given, value))
                });
                Value::Object(fields.collect())
            }
            other => other.clone(),
        }
    }
}

fn is_made(id: &str) -> bool {
    ["space-", "cat-", "space_", "cat_", "made-"]
        .iter()
        .any(|kind| id.starts_with(kind))
}

#[test]
fn the_dialogs_say_and_do_what_the_typescript_ones_do() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/dialogs.json");
    let json = std::fs::read_to_string(file).expect("a golden file");
    let cases: Vec<Case> = serde_json::from_str(&json).expect("a golden file in this shape");
    assert!(!cases.is_empty());
    for (at, Case { input, output }) in cases.into_iter().enumerate() {
        let mut time = TestRuntime::starting_at(NOW);
        let (app, backend) = app_of(&time, &input.spaces, [Feature::Blocking]);
        if !input.works {
            let down = Error::new(ErrorKind::Unreachable, "down");
            backend.set_blocked.always(Err(down));
        }
        for op in input.setup {
            apply(&app.stores, &app.spaces, op);
        }
        let order = TitleOrder::new("en").unwrap();
        let runtime = time.runtime.clone();
        let overview = Overview::new(runtime, &app.stores, &app.spaces, Rc::new(order), false);
        let given = input.spaces.to_string();
        let (mut ours, mut theirs) = (Names::default(), Names::default());

        let mut dialog = Dialog::open(&app, input.dialog);
        let mut closed = false;
        let steps = std::iter::once(None).chain(input.steps.into_iter().map(Some));
        for (n, (step, expected)) in steps.zip(output).enumerate() {
            match (step, &mut dialog) {
                (Some(Step::Op(op)), _) => apply(&app.stores, &app.spaces, op),
                (Some(Step::Confirm), Some(open)) => closed = open.confirm(&app, &mut time),
                (Some(Step::Cancel), Some(_)) => closed = true,
                (Some(step), Some(open)) => open.change(&overview, step),
                (None, _) | (_, None) => {}
            }
            time.settle();
            if closed {
                dialog = None;
            }
            let ui = app.stores.ui.get();
            let spaces = app.spaces.get();
            let places = spaces.data().ordered_ids().cloned().map(Place::Space);
            let open: serde_json::Map<_, _> = std::iter::once(Place::Home)
                .chain(places)
                .filter_map(|p| Some((place_name(&p).to_owned(), json!(ui.open_in(&p)?))))
                .collect();
            let look = dialog.as_ref().and_then(|d| d.look(&app, &overview));
            let now = json!({
                "closed": closed,
                "look": look,
                "spaces": spaces.data().all().map(space).collect::<Vec<_>>(),
                "rail": rail(&app),
                "place": place_name(ui.place()),
                "open": open,
            });
            for part in ["closed", "look", "spaces", "rail", "place", "open"] {
                assert_eq!(
                    ours.in_place_of(&given, &now[part]),
                    theirs.in_place_of(&given, &expected[part]),
                    "case {at}, step {n}, {part}"
                );
            }
        }
    }
}
