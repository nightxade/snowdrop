//! What is around the messages of an open chat: the pills over them, what is above the first one,
//! and what a screen reader is told.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use common::app::app_of;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::services::inbox::News;
use snowdrop_core::stores::conversations::Unread;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ConversationId, Message, MessageId, Seq};
use snowdrop_theme::engine::Shell;
use snowdrop_view::{
    Announcer, Around, Divider, Goal, Line, Position, Shows, Start, began_to_send,
};

const HOUR: i64 = 3_600_000;

const AT_END: Position = Position {
    follows: true,
    at_end: true,
    far: false,
    divider: Some(Divider::Below),
};
const UP: Position = Position {
    follows: false,
    at_end: false,
    far: false,
    divider: Some(Divider::Below),
};
const FAR_UP: Position = Position { far: true, ..UP };
const BELOW_NEWS: Position = Position {
    divider: Some(Divider::Above),
    ..UP
};

struct Chat {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    id: ConversationId,
}

fn chat() -> Chat {
    let time = TestRuntime::starting_at(common::NOW);
    let spaces = json!({ "spaces": {}, "order": [], "assignments": {} });
    let (app, _) = app_of(&time, &spaces, []);
    let id = ConversationId::group("walks");
    let group = Conversation::group(id.clone(), "Walks".to_owned(), vec!["me".into()]);
    app.stores.conversations.update(|c| c.upsert_many([group]));
    Chat { time, app, id }
}

impl Chat {
    /// The first has the number 1.
    fn message(&self, who: &str, number: i32) -> Message {
        Message {
            seq: Some(Seq::from(number)),
            body: format!("text {number}"),
            ..Message::new(self.id.clone(), who.into(), HOUR * i64::from(number))
        }
    }

    fn show(&self, messages: Vec<Message>, before: bool, after: bool) {
        let store = &self.app.stores.messages;
        store.update(|m| m.replace_window(&self.id, messages, before, after));
    }

    fn receive(&self, message: Message) {
        self.app.stores.messages.update(|m| m.append_live(message));
    }

    fn unread(&self, count: u32) {
        let unread = Unread { count, mentions: 0 };
        let conversations = &self.app.stores.conversations;
        conversations.update(|c| c.set_unread(&self.id, unread));
    }

    /// Read up to the first of three messages, with four unread.
    fn with_news() -> Self {
        let chat = chat();
        chat.show(
            (1..4).map(|n| chat.message("bo", n)).collect(),
            false,
            false,
        );
        let seq = Some(Seq::from(1));
        chat.app
            .stores
            .ui
            .update(|ui| ui.set_unread_marker(&chat.id, seq));
        chat.unread(4);
        chat
    }

    fn wait(&mut self, ms: u64) {
        self.time.advance(Duration::from_millis(ms));
    }

    fn around(&self) -> Around {
        let dates = DateFormat::new(jiff::tz::TimeZone::UTC, "en-GB").unwrap();
        Around::new(&self.app, Rc::new(dates), self.id.clone())
    }
}

fn news(around: &Around) -> Option<String> {
    around.pills.get().news.clone()
}

fn latest(around: &Around) -> Option<(String, bool)> {
    let pills = around.pills.get();
    let latest = pills.latest.as_ref();
    latest.map(|latest| (latest.label.clone(), latest.has_news))
}

fn says(label: &str, has_news: bool) -> (String, bool) {
    (label.to_owned(), has_news)
}

// How many are new

#[test]
fn news_out_of_sight_above_are_counted_from_when_they_began() {
    let chat = Chat::with_news();
    let around = chat.around();
    // Nothing is said before it is known where the reader is.
    assert_eq!(news(&around), None);
    around.moved_to(BELOW_NEWS);
    let since = "4 new messages since 02:00";
    assert_eq!(news(&around).as_deref(), Some(since));
    assert_eq!(around.goal(), Goal::Divider);
    chat.unread(5);
    let since = "5 new messages since 02:00";
    assert_eq!(news(&around).as_deref(), Some(since));
    chat.app
        .stores
        .settings
        .update(|s| s.appearance.clock24h = false);
    assert_eq!(
        news(&around).as_deref(),
        Some("5 new messages since 2:00 AM")
    );
}

#[test]
fn nothing_is_said_of_news_the_reader_can_see_or_comes_to() {
    let chat = Chat::with_news();
    let around = chat.around();
    around.moved_to(UP);
    assert_eq!(news(&around), None);
    // What was unread at first counts until it was seen, even if it is read by then.
    chat.unread(0);
    around.moved_to(BELOW_NEWS);
    assert!(news(&around).is_some());
    around.moved_to(Position {
        divider: Some(Divider::Visible),
        ..UP
    });
    around.moved_to(BELOW_NEWS);
    assert_eq!(news(&around), None);
}

#[test]
fn news_that_are_not_loaded_are_still_said() {
    let chat = Chat::with_news();
    let around = chat.around();
    around.moved_to(Position {
        divider: None,
        ..UP
    });
    assert_eq!(news(&around).as_deref(), Some("4 new messages"));
    assert_eq!(around.goal(), Goal::FirstUnread);
}

#[test]
fn marking_as_read_hides_the_news_until_there_are_others() {
    let mut chat = Chat::with_news();
    let around = chat.around();
    around.moved_to(BELOW_NEWS);
    around.mark_read();
    assert_eq!(news(&around), None);
    chat.time.settle();
    let conversations = &chat.app.stores.conversations;
    assert_eq!(conversations.get().unread(&chat.id).count, 0);
    // The reader keeps their place.
    let marker = chat.app.stores.ui.get().unread_marker(&chat.id);
    assert_eq!(marker, Some(Seq::from(1)));
    chat.unread(1);
    assert_eq!(news(&around).as_deref(), Some("1 new message"));
    assert_eq!(around.goal(), Goal::Present);
}

// The way to the latest

#[test]
fn the_way_to_the_latest_shows_from_far_away() {
    let chat = Chat::with_news();
    chat.unread(0);
    let around = chat.around();
    around.moved_to(AT_END);
    assert_eq!(latest(&around), None);
    around.moved_to(UP);
    assert_eq!(latest(&around), None);
    around.moved_to(FAR_UP);
    assert_eq!(latest(&around), Some(says("Jump to latest", false)));
    chat.unread(1);
    assert_eq!(latest(&around), Some(says("1 new message", true)));
    chat.unread(99);
    assert_eq!(latest(&around), Some(says("99 new messages", true)));
    chat.unread(100);
    assert_eq!(latest(&around), Some(says("99+ new messages", true)));
}

#[test]
fn it_shows_wherever_the_reader_is_among_older_messages() {
    let chat = Chat::with_news();
    chat.unread(0);
    chat.show(vec![chat.message("bo", 1)], true, true);
    let around = chat.around();
    around.moved_to(UP);
    assert_eq!(latest(&around), Some(says("Jump to latest", false)));
}

#[test]
fn it_shows_when_something_arrives_below() {
    let chat = Chat::with_news();
    chat.unread(0);
    let around = chat.around();
    around.moved_to(UP);
    chat.receive(chat.message("bo", 4));
    chat.unread(1);
    assert_eq!(latest(&around), Some(says("1 new message", true)));
    around.moved_to(AT_END);
    around.moved_to(UP);
    assert_eq!(latest(&around), None);
    // Also when the reader was taken to the end.
    chat.receive(chat.message("bo", 5));
    assert!(latest(&around).is_some());
    around.went_to_latest();
    assert_eq!(latest(&around), None);
}

/// The boxed layout has room for chips only.
#[test]
fn boxed_both_say_it_in_a_word_or_two() {
    let chat = Chat::with_news();
    chat.app
        .stores
        .settings
        .update(|settings| settings.appearance.shell = Shell::Tui);
    let around = chat.around();
    around.moved_to(BELOW_NEWS);
    assert_eq!(news(&around).as_deref(), Some("[4 new ↓]"));
    around.moved_to(FAR_UP);
    chat.unread(0);
    assert_eq!(latest(&around), Some(says("[latest ↓]", false)));
    chat.unread(120);
    assert_eq!(latest(&around), Some(says("[99+ new ↓]", true)));
}

#[test]
fn it_does_not_show_for_what_is_no_news() {
    let chat = Chat::with_news();
    chat.unread(0);
    let around = chat.around();
    // The reader is there and follows.
    around.moved_to(AT_END);
    chat.receive(chat.message("bo", 4));
    around.moved_to(UP);
    assert_eq!(latest(&around), None);
    // The user's own, from here and from the phone.
    let mine = Message {
        id: MessageId::pending("n1"),
        nonce: Some("n1".to_owned()),
        seq: None,
        ..chat.message("me", 5)
    };
    chat.receive(mine);
    chat.receive(chat.message("me", 6));
    assert_eq!(latest(&around), None);
    // A line about the chat, and a message that is gone from the end.
    let line = Message {
        kind: MessageKind::System,
        ..chat.message("bo", 7)
    };
    let id = line.id.clone();
    chat.receive(line);
    let messages = &chat.app.stores.messages;
    messages.update(|m| m.remove(&chat.id, &[id]));
    assert_eq!(latest(&around), None);
    // Another part of the chat.
    let others = (20..24).map(|n| chat.message("bo", n)).collect();
    chat.show(others, true, false);
    assert_eq!(latest(&around), None);
}

#[test]
fn only_a_message_that_begins_to_go_out_is_followed() {
    let line = |key: &str, id: MessageId| Line {
        key: key.to_owned(),
        shows: Shows::Message { id, opens: true },
    };
    let old = line("a", MessageId::new(&"bo".into(), 1));
    let pending = line("n1", MessageId::pending("n1"));
    let sent = line("n1", MessageId::new(&"me".into(), 2));
    let with = |last: &Line| vec![old.clone(), last.clone()];
    let before = [old.clone()];
    assert!(began_to_send(&before, &with(&pending)));
    assert!(!began_to_send(&with(&pending), &with(&pending)));
    assert!(!began_to_send(&with(&pending), &with(&sent)));
    assert!(!began_to_send(&before, &with(&sent)));
    // A chat that opens decides by itself where.
    assert!(!began_to_send(&[], &with(&pending)));
}

// What is above the first message

#[test]
fn placeholders_stand_in_until_the_beginning_is_there() {
    let chat = chat();
    let start = || Start::of(&chat.app, &chat.id).unwrap();
    assert_eq!(start(), Start::Loading(8));
    chat.show(vec![chat.message("bo", 9)], true, false);
    assert_eq!(start(), Start::Loading(3));
    chat.show(vec![chat.message("bo", 1)], false, false);
    let Start::Intro(intro) = start() else {
        panic!("all of it is loaded");
    };
    assert_eq!(intro.title, "Walks");
    let text = "This is the start of your history in \u{2068}Walks\u{2069} on this device.";
    assert_eq!(intro.text, text);
    assert_eq!((intro.safety, intro.older), (None, None));
}

#[test]
fn the_beginning_with_a_person_names_them_and_speaks_of_safety() {
    let chat = chat();
    let bo = Contact {
        name: "Bo Lind".to_owned(),
        ..snowdrop_core::testing::contact("bo")
    };
    chat.app.stores.contacts.update(|c| c.upsert(bo));
    let direct = Conversation::direct(&"me".into(), &"bo".into(), "Bo");
    let id = direct.id.clone();
    chat.app
        .stores
        .conversations
        .update(|c| c.upsert_many([direct]));
    let messages = &chat.app.stores.messages;
    messages.update(|m| m.replace_window(&id, vec![], false, false));
    let Some(Start::Intro(intro)) = Start::of(&chat.app, &id) else {
        panic!("all of it is loaded");
    };
    assert!(intro.text.contains("history with \u{2068}Bo Lind\u{2069}"));
    assert!(intro.safety.is_some());
}

// What a screen reader is told

struct Told {
    texts: Rc<RefCell<Vec<String>>>,
    _announcer: Announcer,
}

fn listen(chat: &Chat) -> Told {
    let texts: Rc<RefCell<Vec<String>>> = Rc::default();
    let says = Rc::clone(&texts);
    let say = move |text: &str| says.borrow_mut().push(text.to_owned());
    let announcer = Announcer::new(&chat.app, chat.id.clone(), say);
    Told {
        texts,
        _announcer: announcer,
    }
}

fn arrives(chat: &Chat, message: Message) {
    chat.app.sync.news().emit(&News::Message {
        message: Rc::new(message),
        live: true,
        server_at: None,
    });
}

#[test]
fn messages_that_arrive_are_told_together() {
    let mut chat = chat();
    let told = listen(&chat);
    arrives(&chat, chat.message("bo", 1));
    let long = Message {
        body: "é".repeat(200),
        ..chat.message("cy", 2)
    };
    arrives(&chat, long);
    chat.wait(1499);
    assert!(told.texts.borrow().is_empty());
    chat.wait(1);
    let cut = format!("Someone: text 1. Someone: {}…", "é".repeat(140));
    assert_eq!(*told.texts.borrow(), [cut]);
    // The next ones are told by themselves.
    let empty = Message {
        body: String::new(),
        ..chat.message("bo", 3)
    };
    arrives(&chat, empty);
    chat.wait(1500);
    assert_eq!(told.texts.borrow()[1], "Someone: sent a message");
}

#[test]
fn the_same_words_are_told_each_time() {
    let mut chat = chat();
    let told = listen(&chat);
    for number in 1..3 {
        let ok = Message {
            body: "ok".to_owned(),
            ..chat.message("bo", number)
        };
        arrives(&chat, ok);
        chat.wait(2200);
    }
    assert_eq!(*told.texts.borrow(), ["Someone: ok", "Someone: ok"]);
}

#[test]
fn a_burst_is_told_once_or_twice() {
    let mut chat = chat();
    let told = listen(&chat);
    for number in 1..11 {
        arrives(&chat, chat.message("bo", number));
        chat.wait(150);
    }
    chat.wait(2500);
    assert!((1..3).contains(&told.texts.borrow().len()));
}

#[test]
fn many_messages_are_only_counted() {
    let mut chat = chat();
    let names = [("bo", "Bo"), ("cy", "Cy"), ("di", "Di"), ("ed", "Ed")];
    let contacts = names.map(|(id, name)| Contact {
        name: name.to_owned(),
        ..snowdrop_core::testing::contact(id)
    });
    chat.app.stores.contacts.update(|c| c.upsert_many(contacts));
    let told = listen(&chat);
    for (number, who) in (1..).zip(["bo", "cy", "bo", "di"]) {
        arrives(&chat, chat.message(who, number));
    }
    chat.wait(1500);
    for (number, who) in (5..).zip(["bo", "cy", "di", "ed", "ed"]) {
        arrives(&chat, chat.message(who, number));
    }
    chat.wait(1500);
    let expected = [
        "4 new messages from Bo, Cy, Di",
        "5 new messages from Bo, Cy, Di and others",
    ];
    assert_eq!(*told.texts.borrow(), expected);
}

#[test]
fn what_is_no_news_here_is_not_told() {
    let mut chat = chat();
    let told = listen(&chat);
    arrives(&chat, chat.message("me", 1));
    let line = Message {
        kind: MessageKind::System,
        ..chat.message("bo", 2)
    };
    arrives(&chat, line);
    let elsewhere = Message {
        conversation_id: ConversationId::group("books"),
        ..chat.message("bo", 3)
    };
    arrives(&chat, elsewhere);
    chat.wait(5000);
    assert!(told.texts.borrow().is_empty());
}
