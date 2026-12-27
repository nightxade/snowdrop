//! The new message window lists whom the TypeScript's does (`native/oracle`), and looks people up.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use common::app::app_of;
use serde::Deserialize;
use serde_json::{Value, json};
use snowdrop_app::Snowdrop;
use snowdrop_core::Subscription;
use snowdrop_core::backend::{Feature, Lookup};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::ConversationId;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::contacts::composable_contacts;
use snowdrop_domain::recipient::RecipientQuery;
use snowdrop_view::new_message::{NewMessage, matches};

#[derive(Deserialize)]
struct Case {
    input: Input,
    output: Value,
}

#[derive(Deserialize)]
struct Input {
    query: String,
    own: Option<String>,
    contacts: Vec<Known>,
}

#[derive(Deserialize)]
struct Known {
    id: String,
    name: String,
    number: Option<String>,
    not: Option<String>,
}

impl From<Known> for Contact {
    fn from(known: Known) -> Self {
        let not = |what: &str| known.not.as_deref() == Some(what);
        Self {
            is_self: not("isSelf"),
            blocked: not("blocked"),
            hidden: not("hidden"),
            unregistered: not("unregistered"),
            id: known.id.as_str().into(),
            name: known.name,
            number: known.number,
            ..Self::default()
        }
    }
}

#[test]
fn it_lists_whom_the_web_does() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/new_message.json");
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert!(cases.len() >= 500);
    let order = TitleOrder::new("en").unwrap();
    for Case { input, output } in cases {
        let contacts: Vec<Contact> = input.contacts.into_iter().map(Into::into).collect();
        let listed = composable_contacts(&contacts, None, &order);
        let found = matches(&input.query, listed, input.own.as_deref(), &order);
        let people = found
            .people
            .iter()
            .map(|(who, marks)| json!([who.id, marks]));
        let ours = json!({
            "people": people.collect::<Vec<_>>(),
            "find": found.stranger.map(|query| match query {
                RecipientQuery::Phone(number) => json!({ "phone": number }),
                RecipientQuery::Username(name) => json!({ "username": name }),
            }),
            "needsCountryCode": found.needs_country_code,
        });
        assert_eq!(ours, output, "{}", input.query);
    }
}

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    window: NewMessage,
    opened: Rc<RefCell<Vec<ConversationId>>>,
    _watching: Subscription,
}

impl Here {
    fn with(features: impl IntoIterator<Item = Feature>) -> Self {
        let mut time = TestRuntime::starting_at(common::NOW);
        let (app, backend) = app_of(&time, &json!({"spaces": {}, "rail": []}), features);
        time.settle();
        let ben = Contact {
            id: "ben".into(),
            name: "Ben Franklin".to_owned(),
            number: Some("+12025550123".to_owned()),
            ..Contact::default()
        };
        app.stores.contacts.update(|c| c.upsert(ben));
        let window = NewMessage::new(&app, &Rc::new(TitleOrder::new("en").unwrap()));
        let opened: Rc<RefCell<Vec<_>>> = Rc::default();
        let into = Rc::clone(&opened);
        let watching = window.found().subscribe(move |chat: &ConversationId| {
            into.borrow_mut().push(chat.clone());
        });
        backend.take_asked();
        Self {
            time,
            app,
            backend,
            window,
            opened,
            _watching: watching,
        }
    }

    fn new() -> Self {
        Self::with([Feature::Lookup, Feature::Groups])
    }

    fn look_up(&mut self, text: &str) {
        self.window.set_query(text);
        self.window.look_up();
        self.time.settle();
    }
}

fn found(id: &str, number: Option<&str>) -> Lookup {
    Lookup::Found {
        id: id.into(),
        number: number.map(str::to_owned),
        username: None,
        name: None,
    }
}

#[test]
fn contacts_are_offered_and_a_group_until_something_is_typed() {
    let here = Here::new();
    let shown = here.window.shown();
    assert!(shown.offers_group && shown.stranger.is_none());
    assert_eq!(shown.people[0].name, "Ben Franklin");
    assert_eq!(shown.people[0].number.as_deref(), Some("+1 202 555 0123"));
    here.window.set_query("zzz");
    let shown = here.window.shown();
    assert!(!shown.offers_group && shown.people.is_empty());
    assert_eq!(shown.nothing, "No contacts match “zzz”.");
    here.window.set_query("07911 123456");
    assert_eq!(
        here.window.shown().nothing,
        "To look up a number, include its country code, like +1 202 555 0123."
    );
}

#[test]
fn nobody_is_looked_up_where_that_cannot_be_done() {
    let mut here = Here::with([]);
    assert!(!here.window.shown().offers_group);
    here.look_up("+1 202 555 0190");
    assert!(here.window.shown().stranger.is_none());
    assert_eq!(here.backend.take_asked(), Vec::<String>::new());
    here.window.set_query("07911 123456");
    assert_eq!(
        here.window.shown().nothing,
        "No contacts match “07911 123456”."
    );
}

#[test]
fn someone_new_is_looked_up_once_and_gets_an_empty_chat() {
    let mut here = Here::new();
    let answer = here.backend.look_up.held();
    here.look_up("+1 (202) 555-0190");
    let shown = here.window.shown();
    let stranger = shown.stranger.unwrap();
    assert!(stranger.by_phone);
    assert_eq!(stranger.label, "+1 202 555 0190");
    assert_eq!(shown.busy.as_deref(), Some("Looking up +1 202 555 0190…"));
    here.window.look_up();
    here.time.settle();
    assert_eq!(here.backend.take_asked().len(), 1);

    answer
        .send(Ok(Some(found("carol", Some("+12025550190")))))
        .unwrap();
    here.time.settle();
    let chat = ConversationId::direct(&"carol".into());
    assert_eq!(*here.opened.borrow(), std::slice::from_ref(&chat));
    let conversations = here.app.stores.conversations.get();
    let begun = conversations.get(&chat).unwrap();
    assert_eq!(begun.title, "+1 202 555 0190");
    assert_eq!(begun.last_activity_at, 0);
    let contacts = here.app.stores.contacts.get();
    let carol = contacts.get(&"carol".into()).unwrap();
    assert_eq!(carol.number.as_deref(), Some("+12025550190"));
    // Nothing is sent until the first message.
    assert_eq!(here.backend.take_asked(), Vec::<String>::new());
    assert!(here.window.shown().busy.is_none());
}

#[test]
fn a_username_is_looked_up_and_someone_known_keeps_their_name() {
    let mut here = Here::new();
    here.backend.look_up.once(Ok(Some(found("dana", None))));
    here.look_up("@dana.07");
    let dana = ConversationId::direct(&"dana".into());
    let title = |chat| {
        here.app
            .stores
            .conversations
            .get()
            .get(chat)
            .unwrap()
            .title
            .clone()
    };
    assert_eq!(title(&dana), "@dana.07");
    here.backend.look_up.once(Ok(Some(found("ben", None))));
    here.look_up("zed.42");
    let ben = ConversationId::direct(&"ben".into());
    let title = |chat| {
        here.app
            .stores
            .conversations
            .get()
            .get(chat)
            .unwrap()
            .title
            .clone()
    };
    assert_eq!(title(&ben), "Ben Franklin");
    assert_eq!(*here.opened.borrow(), [dana, ben]);
}

#[test]
fn it_says_why_nobody_was_found() {
    let mut here = Here::new();
    let cases = [
        (
            "+44 20 7123 4567",
            Ok(Some(Lookup::NotRegistered)),
            "User not found. “+442071234567” is not a Signal user.",
        ),
        (
            "ghost.99",
            Ok(Some(Lookup::NotRegistered)),
            "@ghost.99 is not a Signal user. Make sure you’ve entered the complete username.",
        ),
        (
            "ghost.99",
            Ok(Some(Lookup::RateLimited)),
            "Too many lookups in a short time. Wait a little while, then try again.",
        ),
        (
            "ghost.99",
            Err(Error::new(ErrorKind::ConnectionLost, "")),
            "Failed to fetch username. Check your connection and try again.",
        ),
        (
            "+12025550190",
            Err(Error::new(ErrorKind::ConnectionLost, "")),
            "Failed to fetch phone number. Check your connection and try again.",
        ),
    ];
    for (typed, answer, says) in cases {
        here.backend.look_up.once(answer);
        here.look_up(typed);
        let shown = here.window.shown();
        assert_eq!(shown.failure.as_deref(), Some(says));
        assert!(shown.stranger.is_some() && shown.busy.is_none());
    }
    here.window.set_query("ghost.9");
    assert!(here.window.shown().failure.is_none());
    assert!(here.opened.borrow().is_empty());
}

#[test]
fn an_answer_that_comes_after_something_else_was_typed_is_dropped() {
    let mut here = Here::new();
    let answer = here.backend.look_up.held();
    here.look_up("+12025550190");
    here.window.set_query("ben");
    drop(answer.send(Ok(Some(found("late", None)))));
    here.time.settle();
    assert!(here.opened.borrow().is_empty());
    assert!(here.app.stores.contacts.get().get(&"late".into()).is_none());
    assert!(here.window.shown().busy.is_none());
}
