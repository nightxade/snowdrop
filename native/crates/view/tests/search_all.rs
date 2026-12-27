//! The search over all chats: names, messages of the whole history, and what happens to them
//! while they are looked at.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::rc::Rc;
use std::time::Duration;

use common::app::app_of;
use futures_channel::oneshot;
use jiff::tz::TimeZone;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::archive::Step;
use snowdrop_core::stores::ui::Place;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::{Millis, Seq};
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ConversationId, Message};
use snowdrop_view::{Everywhere, Overview, SearchAll};

const NOW: Millis = 1_790_770_800_000;

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    search: SearchAll,
}

fn walks() -> ConversationId {
    ConversationId::group("walks")
}

fn bo() -> ConversationId {
    ConversationId::direct(&"bo".into())
}

fn said(chat: &ConversationId, at: Millis, body: &str) -> Message {
    Message {
        body: body.to_owned(),
        seq: i32::try_from(at).ok().map(Seq::from),
        ..Message::new(chat.clone(), "bo".into(), at)
    }
}

impl Here {
    /// A group in a space and a chat with Bo, whose history has these messages.
    fn with(messages: Vec<Message>) -> Self {
        let mut time = TestRuntime::starting_at(NOW);
        let category = json!({
            "id": "c", "name": "All", "collapsed": false, "conversationIds": [walks()],
        });
        let space = json!({
            "id": "club", "name": "Club", "hue": 1, "muted": false, "categories": [category],
        });
        let spaces = json!({
            "spaces": { "club": space }, "rail": [{ "type": "space", "id": "club" }],
        });
        let (app, _) = app_of(&time, &spaces, []);
        let person = Contact {
            id: "bo".into(),
            name: "Bo Lind".to_owned(),
            ..Contact::default()
        };
        app.stores.contacts.update(|c| c.upsert(person));
        let group = Conversation::group(walks(), "Walks", vec!["me".into(), "bo".into()]);
        let direct = Conversation::direct(&"me".into(), &"bo".into(), "Bo Lind");
        let chats = [group, direct];
        app.stores.conversations.update(|c| c.upsert_many(chats));
        let kept = app.app().archive.run(move |history| {
            for message in messages {
                history.upsert(message, |_, new| new)?;
            }
            Ok(())
        });
        time.block_on(kept).unwrap();
        let order = Rc::new(TitleOrder::new("en").unwrap());
        let runtime = time.runtime.clone();
        let overview = Overview::new(runtime, &app.stores, &app.spaces, order, false);
        let dates = Rc::new(DateFormat::new(TimeZone::UTC, "en").unwrap());
        let search = SearchAll::new(&app, &Rc::new(overview), &dates);
        time.settle();
        Self { time, app, search }
    }

    fn type_in(&mut self, text: &str) -> Everywhere {
        self.search.set_query(text);
        self.time.advance(Duration::from_millis(200));
        self.time.settle();
        self.search.shown()
    }

    fn texts(&mut self) -> Vec<String> {
        self.time.settle();
        texts(&self.search.shown())
    }
}

fn texts(shown: &Everywhere) -> Vec<String> {
    let texts = shown.messages.iter().map(|m| m.snippet.text.clone());
    texts.collect()
}

fn fish() -> Here {
    Here::with(vec![
        said(&walks(), 1, "first zebrafish sighting"),
        said(&bo(), 2, "second zebrafish sighting"),
        said(&bo(), 3, "a carp"),
    ])
}

#[test]
fn messages_of_every_chat_are_found_the_latest_first() {
    let mut here = fish();
    let shown = here.type_in(" zebrafish ");
    assert_eq!(
        texts(&shown),
        ["second zebrafish sighting", "first zebrafish sighting"]
    );
    assert_eq!(shown.status, "2 messages found");
    let [second, first] = &shown.messages[..] else {
        panic!("two");
    };
    assert_eq!(second.snippet.marks, (7..16).collect::<Vec<_>>());
    assert_eq!(second.author, "Bo Lind");
    assert_eq!(second.context.as_deref(), Some("@Bo Lind"));
    assert_eq!(second.place, Place::Home);
    assert_eq!(first.context.as_deref(), Some("#Walks"));
    assert_eq!(first.place, Place::Space("club".into()));
    assert_eq!(here.type_in("carp").status, "1 message found");
}

#[test]
fn chats_are_found_by_name_at_once() {
    let mut here = fish();
    here.search.set_query("bo");
    let shown = here.search.shown();
    assert_eq!(shown.people[0].title, "Bo Lind");
    assert!(shown.groups.is_empty() && shown.searching);
    let shown = here.type_in("walks");
    assert_eq!(shown.groups[0].title, "Walks");
    assert!(!shown.searching && shown.messages.is_empty());
    assert!(!shown.is_empty());
    assert!(here.type_in("qqqzzz").is_empty());
    here.search.set_query("");
    assert!(here.search.shown() == Everywhere::default());
}

#[test]
fn what_is_found_follows_the_stores_without_another_search() {
    let mut here = fish();
    here.type_in("zebrafish");
    // It would be seen.
    here.app.app().archive.script([Step::Fail]);
    // No chat is open: nothing in memory has them.
    let second = said(&bo(), 2, "").id;
    let messages = here.app.stores.messages.clone();
    messages.update(|m| m.remove(&bo(), &[second]));
    assert_eq!(here.texts(), ["first zebrafish sighting"]);

    messages.update(|m| m.replace_window(&bo(), vec![said(&bo(), 3, "a carp")], false, false));
    let new = said(&bo(), 9, "fresh zebrafish");
    messages.update(|m| {
        m.append_live(new.clone());
        m.append_live(said(&bo(), 10, "other words"));
    });
    assert_eq!(
        here.texts(),
        ["fresh zebrafish", "first zebrafish sighting"]
    );
    messages.update(|m| {
        m.update(&bo(), &new.id, |m| {
            "a zebrafish, edited".clone_into(&mut m.body);
        });
    });
    assert_eq!(here.texts()[0], "a zebrafish, edited");
    messages.update(|m| {
        m.update(&bo(), &new.id, |m| "fresh carp".clone_into(&mut m.body));
    });
    assert_eq!(here.texts(), ["first zebrafish sighting"]);
}

#[test]
fn a_late_answer_does_not_replace_a_newer_one() {
    let mut here = fish();
    let (_answer, held) = oneshot::channel();
    here.app.app().archive.script([Step::Hold(held)]);
    let shown = here.type_in("zebrafish");
    assert!(shown.searching && shown.messages.is_empty());
    assert_eq!(shown.status, "Searching messages");
    let shown = here.type_in("carp");
    assert_eq!(texts(&shown), ["a carp"]);
}

#[test]
fn the_same_words_again_keep_what_was_found() {
    let mut here = fish();
    here.type_in("zebrafish");
    here.type_in("");
    let (answer, held) = oneshot::channel();
    here.app.app().archive.script([Step::Hold(held)]);
    here.search.set_query("zebrafish");
    assert_eq!(here.search.shown().messages.len(), 2);
    let shown = here.type_in("zebrafish");
    assert!(shown.searching);
    assert_eq!(shown.messages.len(), 2);
    answer.send(()).unwrap();
    assert_eq!(here.texts().len(), 2);
    assert!(!here.search.shown().searching);
}

#[test]
fn what_cannot_be_read_ends_the_search() {
    let mut here = fish();
    here.app.app().archive.script([Step::Fail]);
    let shown = here.type_in("zebrafish");
    assert!(shown.is_empty() && !shown.searching);
}
