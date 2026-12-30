//! The top of a chat, what is told about it, and the lists of messages that open from there.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use common::app::app_of;
use futures_channel::oneshot;
use jiff::tz::TimeZone;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_core::archive::Step;
use snowdrop_core::backend::{Feature, IdentityTrust};
use snowdrop_core::stores::identities::KnownTrust;
use snowdrop_core::stores::spaces::SpaceId;
use snowdrop_core::stores::ui::{GroupDialog, Modal, Place};
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{Conversation, GroupPermission, GroupPermissions};
use snowdrop_domain::ids::{Millis, Seq};
use snowdrop_domain::message::{BodyRange, MessageStatus, PollContent, RangeKind};
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_view::menu::Choice;
use snowdrop_view::{
    Details, Found, Header, Listing, Results, Search, Searched, What, ask_for_trust,
};

const NOW: Millis = 1_790_770_800_000;

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    dates: Rc<DateFormat>,
}

fn walks() -> ConversationId {
    ConversationId::group("walks")
}

fn dm(who: &str) -> ConversationId {
    ConversationId::direct(&who.into())
}

fn said(by: &str, chat: &ConversationId, at: Millis, body: &str) -> Message {
    Message {
        body: body.to_owned(),
        seq: i32::try_from(at).ok().map(Seq::from),
        ..Message::new(chat.clone(), by.into(), at)
    }
}

fn pinned(message: Message) -> Message {
    Message {
        pinned: Some(true),
        ..message
    }
}

fn mentions_me(message: Message) -> Message {
    let kind = RangeKind::Mention("me".into());
    Message {
        ranges: vec![BodyRange {
            start: 0,
            length: 1,
            kind,
        }],
        ..message
    }
}

impl Here {
    /// A group in a space, a chat with Bo, and the one with oneself.
    fn new() -> Self {
        Self::with([
            Feature::Pins,
            Feature::Groups,
            Feature::Blocking,
            Feature::SafetyNumbers,
        ])
    }

    fn with(features: impl IntoIterator<Item = Feature>) -> Self {
        let time = TestRuntime::starting_at(NOW);
        let category = json!({
            "id": "c", "name": "All", "collapsed": false, "conversationIds": [walks()],
        });
        let space = json!({
            "id": "club", "name": "Club", "hue": 1, "muted": false, "categories": [category],
        });
        let spaces = json!({
            "spaces": { "club": space }, "rail": [{ "type": "space", "id": "club" }],
        });
        let (app, backend) = app_of(&time, &spaces, features);
        let people = [("me", "Sam Park"), ("bo", "Bo Lind")].map(|(id, name)| Contact {
            id: id.into(),
            name: name.to_owned(),
            color: "#123456".to_owned(),
            is_self: id == "me",
            ..Contact::default()
        });
        app.stores.contacts.update(|c| c.upsert_many(people));
        let me = "me".into();
        for chat in [
            Conversation::group(walks(), "Walks", vec!["me".into(), "bo".into()]),
            Conversation::direct(&me, &"bo".into(), "Bo Lind"),
            Conversation::direct(&me, &me, "Note to Self"),
        ] {
            app.stores.local.update(|l| l.mark_accepted(&chat.id, 1));
            app.stores.conversations.update(|c| c.upsert(chat));
        }
        backend.take_asked();
        Self {
            time,
            app,
            backend,
            dates: Rc::new(DateFormat::new(TimeZone::UTC, "en").unwrap()),
        }
    }

    fn change(&self, chat: &ConversationId, change: impl FnOnce(&mut Conversation)) {
        let conversations = &self.app.stores.conversations;
        let mut changed = (**conversations.get().get(chat).unwrap()).clone();
        change(&mut changed);
        conversations.update(|c| c.upsert(changed));
    }

    fn header(&self, chat: &ConversationId) -> Header {
        Header::of(&self.app, chat).unwrap()
    }

    fn details(&self, chat: &ConversationId) -> Details {
        Details::of(&self.app, chat).unwrap()
    }

    fn settings(&self) -> Vec<(String, Option<&'static str>)> {
        let settings = self.details(&walks()).settings;
        settings
            .into_iter()
            .map(|s| (s.item.label, s.value))
            .collect()
    }

    fn store(&mut self, messages: Vec<Message>) {
        let kept = self.app.app().archive.run(move |h| {
            for message in messages {
                h.upsert(message, |_, new| new)?;
            }
            Ok(())
        });
        self.time.block_on(kept).unwrap();
    }

    fn list(&mut self, what: What) -> Results {
        let results = Results::new(&self.app, &self.dates, what);
        assert_eq!(results.listing(), Listing::Loading);
        self.time.settle();
        results
    }
}

fn found(results: &Results) -> Vec<Found> {
    match results.listing() {
        Listing::Here(found) => found,
        other => panic!("{other:?}"),
    }
}

fn texts(results: &Results) -> Vec<String> {
    let text = |found: Found| found.body.pieces.into_iter().map(|piece| piece.text);
    found(results)
        .into_iter()
        .map(|found| text(found).collect())
        .collect()
}

#[test]
fn a_person_has_a_face_and_a_group_a_topic() {
    let here = Here::new();
    let bo = here.header(&dm("bo"));
    assert_eq!(bo.title, "Bo Lind");
    assert_eq!(bo.face.unwrap().initials, "BL");
    assert_eq!((bo.topic, bo.timer), (None, None));
    here.change(&walks(), |chat| {
        chat.description = Some("Every Sunday".to_owned());
        chat.expire_timer_sec = 8 * 3600;
    });
    let walks = here.header(&walks());
    assert!(walks.face.is_none() && walks.has_pins && !walks.verified);
    assert_eq!(walks.topic.as_deref(), Some("Every Sunday"));
    let timer = walks.timer.unwrap();
    assert_eq!(timer.short, "8h");
    assert_eq!(timer.label, "Disappearing messages: 8 hours");
}

#[test]
fn a_chat_that_is_gone_has_neither() {
    let here = Here::with([]);
    assert!(!here.header(&walks()).has_pins);
    here.app
        .stores
        .conversations
        .update(|c| c.remove_many(&[walks()]));
    assert!(Header::of(&here.app, &walks()).is_none());
    assert!(Details::of(&here.app, &walks()).is_none());
}

#[test]
fn whether_someone_is_verified_is_asked_once() {
    let mut here = Here::new();
    ask_for_trust(&here.app, &dm("bo"));
    here.time.settle();
    assert_eq!(here.backend.take_asked().len(), 1);
    let trust = KnownTrust::Key(IdentityTrust::Verified);
    here.app
        .stores
        .identities
        .update(|i| i.set_trust(&"bo".into(), trust));
    for chat in [dm("bo"), dm("me"), walks()] {
        ask_for_trust(&here.app, &chat);
    }
    here.time.settle();
    assert!(here.backend.take_asked().is_empty());
    assert!(here.header(&dm("bo")).verified && here.details(&dm("bo")).verified);
}

#[test]
fn what_is_told_about_a_person() {
    let here = Here::new();
    let bo = here.details(&dm("bo"));
    assert_eq!(
        (bo.meta.as_str(), bo.timer.as_str()),
        ("Direct message", "Off")
    );
    assert!(bo.about.is_none() && bo.settings.is_empty() && bo.leave.is_none());
    let safety = bo.safety.unwrap().choice;
    let modal = Modal::SafetyNumber("bo".into());
    assert_eq!(safety, Choice::Act(Action::Open(modal)));
    assert_eq!(bo.block.unwrap().label, "Block");
    here.app.stores.contacts.update(|contacts| {
        contacts.upsert_many([Contact {
            id: "bo".into(),
            name: "Bo Lind".to_owned(),
            number: Some("+12025550123".to_owned()),
            about: Some("Out walking".to_owned()),
            blocked: true,
            ..Contact::default()
        }]);
    });
    let bo = here.details(&dm("bo"));
    assert_eq!(bo.meta, "+12025550123");
    assert_eq!(bo.about.as_deref(), Some("Out walking"));
    assert_eq!(bo.block.unwrap().label, "Unblock");
    // Nobody verifies or blocks themselves.
    let me = here.details(&dm("me"));
    assert!(me.safety.is_none() && me.block.is_none());
}

#[test]
fn a_group_offers_what_the_user_may_change() {
    let here = Here::new();
    assert!(here.settings().is_empty());
    let only = |rule| {
        move |chat: &mut Conversation| {
            chat.permissions = Some(GroupPermissions {
                add_member: rule,
                edit_details: rule,
                send_messages: GroupPermission::OnlyAdmins,
            });
        }
    };
    here.change(&walks(), only(GroupPermission::EveryMember));
    let labels = |settings: Vec<(String, Option<&'static str>)>| -> Vec<String> {
        settings.into_iter().map(|(label, _)| label).collect()
    };
    assert_eq!(labels(here.settings()), ["Edit group", "Add members"]);
    // Whoever is in can copy a link that is on.
    here.change(&walks(), |chat| {
        chat.invite_link = Some("https://signal.group/#x".to_owned());
    });
    let last = here.settings().pop().unwrap();
    assert_eq!(last, ("Group link".to_owned(), Some("On")));
    here.change(&walks(), |chat| {
        chat.invite_link = None;
        chat.admin_ids = vec!["me".into()];
    });
    let all = ["Edit group", "Add members", "Group link", "Permissions"];
    assert_eq!(labels(here.settings()), all);
    let group = here.details(&walks());
    assert_eq!(group.meta, "Group, 2 members");
    assert_eq!(group.note, Some(("Who can send messages", "Only admins")));
    let leave = Modal::Group {
        chat: walks(),
        dialog: GroupDialog::Leave,
    };
    let does = group.leave.unwrap().choice;
    assert_eq!(does, Choice::Act(Action::Open(leave)));
}

#[test]
fn a_group_that_was_left_says_so() {
    let here = Here::new();
    here.change(&walks(), |chat| {
        chat.left = true;
        chat.admin_ids = vec!["me".into()];
    });
    let group = here.details(&walks());
    let note = ("Your membership", "You left this group");
    assert_eq!(group.note, Some(note));
    assert!(group.leave.is_none() && group.settings.is_empty());
}

#[test]
fn the_pinned_messages_follow_the_chat() {
    let mut here = Here::new();
    let first = pinned(said("bo", &walks(), 1, "the map"));
    let second = said("bo", &walks(), 2, "the hut");
    here.store(vec![first.clone(), second.clone()]);
    let show = |here: &Here, messages: Vec<Message>| {
        let store = &here.app.stores.messages;
        store.update(|m| m.replace_window(&walks(), messages, false, false));
    };
    show(&here, vec![first.clone(), second.clone()]);
    let list = here.list(What::Pinned(walks()));
    assert_eq!(texts(&list), ["the map"]);
    let one = found(&list).remove(0);
    assert_eq!((one.context, one.place), (None, None));
    assert_eq!(
        (one.name.as_str(), one.color.as_str()),
        ("Bo Lind", "#123456")
    );

    let second = pinned(second);
    here.store(vec![second.clone()]);
    show(&here, vec![first, second]);
    here.time.settle();
    assert_eq!(texts(&list), ["the hut", "the map"]);
}

#[test]
fn a_mention_says_where_it_is() {
    let mut here = Here::new();
    let poll = Message {
        poll: Some(PollContent {
            question: "Which day?".to_owned(),
            options: vec!["Sat".to_owned(), "Sun".to_owned()],
            allow_multiple: false,
            votes: Vec::new(),
            ended: false,
            ended_at: None,
        }),
        ..pinned(said("bo", &walks(), 3, ""))
    };
    here.store(vec![
        mentions_me(said("bo", &walks(), 1, "\u{fffc} come along")),
        mentions_me(said("bo", &dm("bo"), 2, "\u{fffc} call me")),
        poll,
    ]);
    let list = here.list(What::Mentions);
    assert_eq!(texts(&list), ["@Sam Park call me", "@Sam Park come along"]);
    let label = found(&list)[1].label();
    assert!(label.starts_with("#Walks, Bo Lind, "), "{label}");
    assert!(label.ends_with(": @Sam Park come along"), "{label}");
    let places: Vec<_> = found(&list)
        .into_iter()
        .map(|found| (found.context.unwrap(), found.place.unwrap()))
        .collect();
    let club = SpaceId::from("club");
    assert_eq!(
        places,
        [
            ("Bo Lind".to_owned(), Place::Home),
            ("#Walks".to_owned(), Place::Space(club)),
        ]
    );
    // A poll has no text: it reads as its question.
    let pins = here.list(What::Pinned(walks()));
    assert_eq!(texts(&pins), ["📊 Poll: Which day?"]);
}

#[test]
fn a_list_that_could_not_be_read_is_read_again() {
    let mut here = Here::new();
    here.store(vec![pinned(said("bo", &walks(), 1, "the map"))]);
    here.app.app().archive.script([Step::Fail]);
    let list = here.list(What::Pinned(walks()));
    assert_eq!(list.listing(), Listing::Failed);
    list.retry();
    assert_eq!(list.listing(), Listing::Loading);
    here.time.settle();
    assert_eq!(texts(&list), ["the map"]);
}

// The search in a chat

fn searched(search: &Search) -> Vec<String> {
    let Searched::Here { found, .. } = search.shown() else {
        panic!("{:?}", search.shown());
    };
    let text = |found: Found| found.body.pieces.into_iter().map(|piece| piece.text);
    found.into_iter().map(|f| text(f).collect()).collect()
}

impl Here {
    fn meetings() -> (Self, Search) {
        let mut here = Self::new();
        here.store(vec![
            said("bo", &walks(), 1, "Meeting at noon"),
            said("bo", &walks(), 2, "meeting at three"),
            said("bo", &dm("bo"), 3, "meeting elsewhere"),
        ]);
        let search = Search::new(&here.app, &here.dates, &walks());
        (here, search)
    }

    fn type_in(&mut self, search: &Search, text: &str) {
        search.set_query(text);
        self.pause();
    }

    fn pause(&mut self) {
        self.time.advance(Duration::from_millis(200));
        self.time.settle();
    }
}

#[test]
fn messages_of_the_chat_with_every_word_are_found() {
    let (mut here, search) = Here::meetings();
    assert_eq!(search.shown(), Searched::Idle);
    search.set_query("  meeting ");
    assert_eq!(search.shown(), Searched::Searching);
    assert!(search.best().is_none());
    here.pause();
    assert_eq!(searched(&search), ["meeting at three", "Meeting at noon"]);
    assert_eq!(search.best(), Some(MessageId::new(&"bo".into(), 2)));
    here.type_in(&search, "noon meeting");
    let Searched::Here { count, current, .. } = search.shown() else {
        panic!();
    };
    assert_eq!((count.as_str(), current), ("1 result", true));
    here.type_in(&search, "midnight");
    assert_eq!(search.shown(), Searched::Nothing("midnight".to_owned()));
    // That is no answer to something else.
    search.set_query("midnigh");
    assert_eq!(search.shown(), Searched::Searching);
    search.set_query("");
    assert_eq!(search.shown(), Searched::Idle);
}

#[test]
fn what_was_found_says_when_it_was_as_days_go_by() {
    let (mut here, search) = Here::meetings();
    here.type_in(&search, "meeting");
    let times = Rc::new(Cell::new(0));
    let _follows = search.changed().subscribe({
        let times = Rc::clone(&times);
        move |()| times.set(times.get() + 1)
    });
    here.time.advance(Duration::from_secs(60));
    assert_eq!(times.get(), 1);
}

#[test]
fn a_list_of_messages_says_when_they_were_as_days_go_by() {
    let mut here = Here::new();
    let list = here.list(What::Mentions);
    let times = Rc::new(Cell::new(0));
    let _follows = list.changed().subscribe({
        let times = Rc::clone(&times);
        move |()| times.set(times.get() + 1)
    });
    here.time.advance(Duration::from_secs(60));
    assert_eq!(times.get(), 1);
}

#[test]
fn what_was_found_for_something_else_is_not_opened() {
    let (mut here, search) = Here::meetings();
    here.type_in(&search, "meeting");
    let (answer, held) = oneshot::channel();
    here.app.app().archive.script([Step::Hold(held)]);
    search.set_query("meeting noon");
    // They stay to be seen, until the next are being looked for.
    assert!(matches!(
        search.shown(),
        Searched::Here { current: false, .. }
    ));
    assert!(search.best().is_none());
    here.pause();
    assert_eq!(search.shown(), Searched::Searching);
    assert!(search.best().is_none());
    answer.send(()).unwrap();
    here.time.settle();
    assert_eq!(search.best(), Some(MessageId::new(&"bo".into(), 1)));
}

#[test]
fn what_is_found_follows_the_chat() {
    let (mut here, search) = Here::meetings();
    let messages = here.app.stores.messages.clone();
    messages.update(|m| m.replace_window(&walks(), Vec::new(), false, false));
    here.type_in(&search, "meeting");
    let seen = Rc::new(Cell::new(0));
    let count = Rc::clone(&seen);
    let _watching = search
        .changed()
        .subscribe(move |()| count.set(count.get() + 1));
    let fresh = said("bo", &walks(), 4, "meeting at five");
    here.store(vec![fresh.clone()]);
    messages.update(|m| m.append_live(fresh.clone()));
    here.pause();
    assert_eq!(searched(&search)[0], "meeting at five");
    // The old ones were there meanwhile.
    assert_eq!(seen.replace(0), 1);

    // A receipt or a reaction changes nothing.
    messages.update(|m| {
        m.update(&walks(), &fresh.id, |m| {
            m.status = MessageStatus::Read;
        });
    });
    here.pause();
    assert_eq!(seen.get(), 0);

    // What cannot be read again is left as it is.
    here.app.app().archive.script([Step::Fail]);
    messages.update(|m| m.remove(&walks(), &[fresh.id]));
    here.pause();
    assert_eq!(searched(&search).len(), 3);
}

#[test]
fn a_mention_is_found_by_the_name_it_shows() {
    let (mut here, search) = Here::meetings();
    here.store(vec![mentions_me(said("bo", &walks(), 5, "\u{fffc} look"))]);
    here.type_in(&search, "sam look");
    assert_eq!(searched(&search).len(), 1);
}

#[test]
fn more_than_can_be_listed_are_not_counted() {
    let (mut here, search) = Here::meetings();
    let many = (10..70).map(|at| said("bo", &walks(), at, "again"));
    here.store(many.collect());
    here.type_in(&search, "again");
    let Searched::Here { count, found, .. } = search.shown() else {
        panic!();
    };
    assert_eq!((count.as_str(), found.len()), ("50+ results", 50));
}
