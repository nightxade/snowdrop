//! What is announced on the desktop, in which words, and when it is taken down.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use snowdrop_core::emitter::Emitter;
use snowdrop_core::services::App;
use snowdrop_core::services::inbox::{Activity, News};
use snowdrop_core::services::notifications::{Desktop, NotificationService};
use snowdrop_core::store::Store;
use snowdrop_core::stores::settings::NotificationMode;
use snowdrop_core::stores::spaces::{SpaceInput, SpacePatch, Spaces, SpacesData};
use snowdrop_core::stores::ui::{Modal, Place};
use snowdrop_core::testing::{FakeBackend, TestRuntime, app};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{Conversation, MuteState};
use snowdrop_domain::ids::{Millis, Seq};
use snowdrop_domain::message::{BodyRange, MessageKind, PollContent, RangeKind, TextStyle};
use snowdrop_domain::{ConversationId, Message};

const NOW: Millis = 1_000_000;
const PREVIEWS_OFF: &str = "New message";

fn walks() -> ConversationId {
    ConversationId::group("walks")
}

fn dm(who: &str) -> ConversationId {
    ConversationId::direct(&who.into())
}

#[derive(Default)]
struct Screen {
    /// `title | body`, in the order shown.
    shown: RefCell<Vec<String>>,
    tags: RefCell<Vec<String>>,
    closed: RefCell<Vec<String>>,
    is_missing: Cell<bool>,
}

impl Desktop for Screen {
    fn show(&self, tag: &str, title: &str, body: &str) -> LocalBoxFuture<'static, bool> {
        self.shown.borrow_mut().push(format!("{title} | {body}"));
        self.tags.borrow_mut().push(tag.to_owned());
        std::future::ready(!self.is_missing.get()).boxed_local()
    }

    fn close(&self, tag: &str) {
        self.closed.borrow_mut().push(tag.to_owned());
    }
}

struct Fixture {
    time: TestRuntime,
    app: Rc<App>,
    spaces: Store<Spaces>,
    news: Emitter<News>,
    screen: Rc<Screen>,
    boost: Rc<RefCell<Option<String>>>,
    service: NotificationService,
}

fn person(id: &str, name: &str) -> Contact {
    Contact {
        id: id.into(),
        name: name.into(),
        in_contacts: true,
        ..Contact::default()
    }
}

impl Fixture {
    fn new() -> Self {
        let time = TestRuntime::starting_at(NOW);
        let backend = FakeBackend::new(person("me", "Me"), []);
        let app = app(&time, &backend);
        let stores = &app.stores;
        stores.session.update(|s| s.me = Some(person("me", "Me")));
        stores.contacts.update(|c| {
            c.upsert(person("ana", "Ana Lima"));
            c.upsert(person("bo", "Bo Chen"));
            c.upsert(Contact {
                in_contacts: false,
                ..person("eve", "Eve Stranger")
            });
        });
        let group = |id: &str, title: &str, members: &[&str]| Conversation {
            title: title.into(),
            member_ids: members.iter().map(|m| (*m).into()).collect(),
            ..common::group(id)
        };
        stores.conversations.update(|c| {
            c.upsert(group("walks", "Climbing", &["me", "ana", "bo"]));
            c.upsert(group("spam", "Free crypto", &["me", "eve"]));
            c.upsert(common::direct("ana"));
            c.upsert(common::direct("eve"));
        });
        stores.ui.update(|u| u.set_window_focused(true));
        let mut made = 0;
        let new_id = Box::new(move |kind: &str| {
            made += 1;
            format!("{kind}-{made}")
        });
        let spaces = Store::new(Spaces::new(SpacesData::default(), new_id));
        let news = Emitter::default();
        let screen = Rc::new(Screen::default());
        let boost: Rc<RefCell<Option<String>>> = Rc::default();
        let reason = Rc::clone(&boost);
        let service = NotificationService::new(
            Rc::clone(&app),
            spaces.clone(),
            news.clone(),
            Rc::clone(&screen) as _,
            Box::new(move |_| reason.borrow_mut().take()),
        );
        service.start();
        Self {
            time,
            app,
            spaces,
            news,
            screen,
            boost,
            service,
        }
    }

    fn arrive(&self, message: Message) {
        self.arrive_dated(message, true, None);
    }

    fn arrive_dated(&self, message: Message, live: bool, server_at: Option<Millis>) {
        self.news.emit(&News::Message {
            message: Rc::new(message),
            live,
            server_at,
        });
    }

    fn activity(&self, what: Activity, message: &Message, who: &str) {
        self.activity_dated(what, message, who, true, None);
    }

    fn activity_dated(
        &self,
        what: Activity,
        message: &Message,
        who: &str,
        live: bool,
        server_at: Option<Millis>,
    ) {
        self.news.emit(&News::Activity {
            what,
            message: Rc::new(message.clone()),
            who: who.into(),
            live,
            server_at,
        });
    }

    /// What was shown since the last call.
    fn shown(&self) -> Vec<String> {
        self.screen.shown.take()
    }

    fn closed(&self) -> usize {
        self.screen.closed.take().len()
    }

    fn open_walks(&self) {
        let ui = &self.app.stores.ui;
        ui.update(|u| u.select_conversation(&walks(), Some(Place::Home)));
    }

    fn previews_off(&self) {
        let settings = &self.app.stores.settings;
        settings.update(|s| s.notifications.show_preview = false);
    }

    fn mode(&self, mode: NotificationMode) {
        let settings = &self.app.stores.settings;
        settings.update(|s| s.notifications.mode = mode);
    }

    fn mute(&self, muted: MuteState) {
        let local = &self.app.stores.local;
        local.update(|l| l.set_muted(&walks(), muted));
    }

    fn read_to(&self, chat: &ConversationId, seq: f64) {
        let cursor = (chat.clone(), Seq::new(seq).unwrap());
        let conversations = &self.app.stores.conversations;
        conversations.update(|c| c.set_read_cursors([cursor]));
    }
}

fn from(who: &str, body: &str) -> Message {
    in_chat(walks(), who, body)
}

fn in_chat(chat: ConversationId, who: &str, body: &str) -> Message {
    Message {
        body: body.into(),
        ..Message::new(chat, who.into(), NOW)
    }
}

fn range(start: i64, length: i64, kind: RangeKind) -> BodyRange {
    BodyRange {
        start,
        length,
        kind,
    }
}

fn mention() -> Message {
    Message {
        ranges: vec![range(0, 1, RangeKind::Mention("me".into()))],
        ..from("ana", "\u{fffc} look")
    }
}

fn spoiler(message: Message) -> Message {
    Message {
        body: "the end: he dies".into(),
        ranges: vec![range(9, 7, RangeKind::Style(TextStyle::Spoiler))],
        ..message
    }
}

fn poll_by(who: &str, question: &str) -> Message {
    Message {
        poll: Some(PollContent {
            question: question.into(),
            options: vec!["a".into(), "b".into()],
            allow_multiple: true,
            ended: false,
            ended_at: None,
            votes: Vec::new(),
        }),
        ..from(who, "")
    }
}

fn reacted(emoji: &str) -> Activity {
    Activity::Reacted {
        emoji: emoji.into(),
        at: NOW,
    }
}

fn taken_back() -> Activity {
    Activity::ReactionTakenBack {
        emoji: "👍".into(),
        at: NOW,
    }
}

// Messages

#[test]
fn a_message_says_where_and_who() {
    let f = Fixture::new();
    f.arrive(from("ana", "hello"));
    f.arrive(in_chat(dm("ana"), "ana", "hi"));
    assert_eq!(f.shown(), ["Climbing | Ana Lima: hello", "Ana Lima | hi"]);
    f.arrive(in_chat(dm("ana"), "ana", ""));
    assert_eq!(f.shown(), ["Ana Lima | New message"]);
    let tags = ["snowdrop:group:walks", "snowdrop:dm:ana", "snowdrop:dm:ana"];
    assert_eq!(f.screen.tags.take(), tags);
}

#[test]
fn nothing_is_said_of_the_users_own_of_lines_or_of_what_was_deleted() {
    let f = Fixture::new();
    f.arrive(from("me", "mine"));
    f.arrive(Message {
        kind: MessageKind::System,
        ..from("ana", "")
    });
    f.arrive(Message {
        deleted: true,
        ..from("ana", "")
    });
    assert!(f.shown().is_empty());
}

#[test]
fn blocked_people_and_groups_are_silent_even_with_a_mention() {
    let f = Fixture::new();
    let block = |blocked| {
        let contacts = &f.app.stores.contacts;
        contacts.update(|c| {
            c.upsert(Contact {
                blocked,
                ..person("ana", "Ana Lima")
            });
        });
    };
    block(true);
    f.arrive(in_chat(dm("ana"), "ana", "hi"));
    f.arrive(mention());
    f.activity(reacted("👍"), &from("me", "mine"), "ana");
    assert!(f.shown().is_empty());
    block(false);
    let conversations = &f.app.stores.conversations;
    let group = (**conversations.get().get(&walks()).unwrap()).clone();
    conversations.update(|c| {
        c.upsert(Conversation {
            blocked: true,
            ..group
        });
    });
    f.arrive(from("bo", "hi"));
    assert!(f.shown().is_empty());
}

#[test]
fn what_waited_on_the_server_is_old_news() {
    let f = Fixture::new();
    f.arrive_dated(from("ana", "behind the first sync"), false, None);
    // Whatever the sender's clock says.
    let fast = Message {
        sent_at: NOW + 60_000,
        ..from("ana", "queued")
    };
    f.arrive_dated(fast, true, Some(NOW - 1));
    f.activity_dated(reacted("👍"), &from("me", ""), "ana", true, Some(NOW - 1));
    f.activity_dated(
        Activity::Voted,
        &poll_by("me", "?"),
        "bo",
        true,
        Some(NOW - 1),
    );
    f.activity_dated(Activity::Voted, &poll_by("me", "?"), "bo", false, None);
    assert!(f.shown().is_empty());
    let slow = Message {
        sent_at: NOW - 60_000,
        ..from("ana", "new")
    };
    f.arrive_dated(slow.clone(), true, Some(NOW));
    f.arrive_dated(slow, true, None);
    f.activity_dated(
        Activity::Voted,
        &poll_by("me", "?"),
        "bo",
        true,
        Some(NOW + 5),
    );
    assert_eq!(f.shown().len(), 3);
}

#[test]
fn nothing_is_said_while_catching_up() {
    let f = Fixture::new();
    let session = &f.app.stores.session;
    session.update(|s| s.set_catching_up(true));
    f.arrive(from("ana", "hello"));
    f.activity(reacted("👍"), &from("me", ""), "ana");
    assert!(f.shown().is_empty());
    session.update(|s| s.set_catching_up(false));
    f.arrive(from("ana", "hello"));
    assert_eq!(f.shown().len(), 1);
}

#[test]
fn a_chat_being_looked_at_is_quiet() {
    let f = Fixture::new();
    let ui = &f.app.stores.ui;
    let hears = || {
        f.arrive(mention());
        !f.shown().is_empty()
    };
    f.open_walks();
    assert!(!hears());
    // Marked unread it is still looked at.
    let local = &f.app.stores.local;
    local.update(|l| l.set_marked_unread(&walks(), true));
    assert!(!hears());
    ui.update(|u| u.set_scrolled_up(&walks(), true));
    assert!(hears(), "it comes in below what shows");
    ui.update(|u| u.set_scrolled_up(&walks(), false));
    ui.update(|u| u.open_modal(Modal::NewMessage));
    assert!(!hears(), "a small dialog leaves it in view");
    ui.update(|u| {
        u.open_modal(Modal::Settings { page: None });
    });
    assert!(hears());
    ui.update(snowdrop_core::stores::ui::Ui::close_modal);
    assert!(!hears());
    ui.update(|u| u.set_window_focused(false));
    assert!(hears());
}

#[test]
fn notifications_can_be_off_or_for_mentions_only() {
    let f = Fixture::new();
    let settings = &f.app.stores.settings;
    settings.update(|s| s.notifications.enabled = false);
    f.arrive(mention());
    settings.update(|s| s.notifications.enabled = true);
    f.mode(NotificationMode::None);
    f.arrive(mention());
    f.mode(NotificationMode::Mentions);
    f.arrive(from("ana", "hello"));
    f.activity(reacted("👍"), &from("me", ""), "ana");
    f.activity(Activity::Voted, &poll_by("me", "?"), "ana");
    assert!(f.shown().is_empty());
    // A direct chat is for the user anyway.
    f.arrive(in_chat(dm("ana"), "ana", "hi"));
    f.arrive(mention());
    assert_eq!(
        f.shown(),
        ["Ana Lima | hi", "Climbing | Ana Lima: @Me look"]
    );
}

#[test]
fn only_a_mention_or_a_plugin_gets_through_a_mute() {
    let f = Fixture::new();
    f.mute(MuteState::Until(NOW + 60_000));
    f.arrive(from("ana", "hello"));
    f.activity(reacted("👍"), &from("me", ""), "ana");
    assert!(f.shown().is_empty());
    f.arrive(mention());
    f.boost.replace(Some("Keyword “deploy”".into()));
    f.arrive(from("ana", "deploy now"));
    assert_eq!(
        f.shown(),
        [
            "Climbing | Ana Lima: @Me look",
            "Climbing | Keyword “deploy” · Ana Lima: deploy now"
        ]
    );
    // A reason has to be one.
    f.boost.replace(Some(String::new()));
    f.arrive(from("ana", "hello"));
    assert!(f.shown().is_empty());
    // A mention speaks for itself.
    f.boost.replace(Some("Keyword “look”".into()));
    f.arrive(mention());
    assert_eq!(f.shown(), ["Climbing | Ana Lima: @Me look"]);
    f.mute(MuteState::Until(NOW - 1));
    f.arrive(from("ana", "hello"));
    assert_eq!(f.shown().len(), 1);
    // A muted space mutes its chats.
    f.spaces.update(|s| {
        let input = SpaceInput {
            name: "S",
            chats: &[walks()],
            ..SpaceInput::default()
        };
        let id = s.create_space(&input);
        let muted = SpacePatch {
            muted: Some(true),
            ..SpacePatch::default()
        };
        s.update_space(&id, &muted);
    });
    f.arrive(from("ana", "hello"));
    assert!(f.shown().is_empty());
}

#[test]
fn the_text_can_be_kept_out() {
    let f = Fixture::new();
    f.arrive(spoiler(from("ana", "")));
    assert_eq!(f.shown(), ["Climbing | Ana Lima: the end: ▒▒▒▒"]);
    f.previews_off();
    f.boost.replace(Some("Keyword “deploy”".into()));
    f.arrive(from("ana", "deploy now"));
    f.activity(Activity::Voted, &poll_by("me", "Where?"), "ana");
    f.activity(reacted("👍"), &from("me", "mine"), "ana");
    let hidden = format!("Climbing | {PREVIEWS_OFF}");
    assert_eq!(f.shown(), vec![hidden; 3]);
}

#[test]
fn a_long_text_is_cut_without_breaking_a_character() {
    let f = Fixture::new();
    let text = |body: String| {
        f.arrive(in_chat(dm("ana"), "ana", &body));
        f.shown().remove(0).replace("Ana Lima | ", "")
    };
    assert_eq!(text("a".repeat(140)), "a".repeat(140));
    assert_eq!(text("a".repeat(141)), "a".repeat(139) + "…");
    let odd = format!("{}{}", "a".repeat(138), "😀".repeat(9));
    assert_eq!(text(odd), "a".repeat(138) + "😀…");
}

#[test]
fn a_poll_is_announced_by_its_question() {
    let f = Fixture::new();
    f.arrive(poll_by("ana", "Where to eat?"));
    assert_eq!(f.shown(), ["Climbing | Ana Lima: 📊 Poll: Where to eat?"]);
}

#[test]
fn a_newer_one_takes_the_place_of_the_older() {
    let f = Fixture::new();
    f.arrive(from("ana", "one"));
    f.arrive(from("ana", "two"));
    let tags = f.screen.tags.take();
    assert_eq!(tags[0], tags[1]);
    assert_eq!(f.closed(), 0, "the desktop replaces it");
}

// People not accepted, and chats not known

#[test]
fn a_strangers_words_stay_out() {
    let f = Fixture::new();
    f.boost.replace(Some("Keyword “seed”".into()));
    f.arrive(in_chat(dm("eve"), "eve", "seed phrase"));
    let spam = ConversationId::group("spam");
    f.arrive(in_chat(spam, "eve", "click this"));
    let mine = in_chat(dm("eve"), "me", "mine");
    f.activity(reacted("👍"), &mine, "eve");
    assert_eq!(
        f.shown(),
        [
            "Eve Stranger | Message Request",
            "Eve Stranger in Free crypto | Message Request",
            "Eve Stranger | Message Request"
        ]
    );
    let local = &f.app.stores.local;
    local.update(|l| l.mark_accepted(&dm("eve"), NOW));
    f.arrive(in_chat(dm("eve"), "eve", "hello again"));
    assert_eq!(f.shown(), ["Eve Stranger | hello again"]);
    f.previews_off();
    f.arrive(in_chat(ConversationId::group("spam"), "eve", "x"));
    let hidden = format!("Eve Stranger in Free crypto | {PREVIEWS_OFF}");
    assert_eq!(f.shown(), [hidden]);
}

#[test]
fn a_chat_not_listed_yet_is_taken_for_a_request() {
    let f = Fixture::new();
    let fresh = ConversationId::group("fresh");
    f.arrive(in_chat(fresh.clone(), "ana", "click this"));
    assert_eq!(f.shown(), ["Ana Lima in a group | Message Request"]);
    f.mode(NotificationMode::Mentions);
    f.arrive(in_chat(fresh.clone(), "ana", "hello"));
    assert!(f.shown().is_empty(), "it is a group");
    f.mode(NotificationMode::All);
    let local = &f.app.stores.local;
    local.update(|l| l.mark_accepted(&fresh, NOW));
    f.arrive(in_chat(fresh, "ana", "hello"));
    assert_eq!(f.shown(), ["Ana Lima in a group | Ana Lima: hello"]);
}

#[test]
fn names_cannot_disguise_the_text() {
    let f = Fixture::new();
    f.app.stores.contacts.update(|c| {
        c.upsert(person("mal", "Ana \u{202e}evil\u{200b}"));
        c.upsert(person("ghost", "\u{3164}"));
    });
    let conversations = &f.app.stores.conversations;
    let group = (**conversations.get().get(&walks()).unwrap()).clone();
    conversations.update(|c| {
        c.upsert(Conversation {
            title: "Club \u{2067}group\u{200b}".into(),
            ..group
        });
    });
    f.arrive(from("mal", "pay now"));
    f.activity(Activity::Voted, &poll_by("me", "Where\u{202e}?"), "mal");
    f.arrive(from("ghost", "hi"));
    f.arrive(from("nobody", "hi"));
    assert_eq!(
        f.shown(),
        [
            "Club group | Ana evil: pay now",
            "Club group | Ana evil voted in the poll \"Where?\"",
            "Club group | Unknown contact: hi",
            "Club group | Unknown contact: hi"
        ]
    );
}

// Reactions and polls

#[test]
fn reactions_and_polls_are_told_in_signals_words() {
    let f = Fixture::new();
    let mine = from("me", "Where to eat?");
    f.activity(reacted("👍"), &mine, "ana");
    f.activity(reacted("❤️"), &spoiler(in_chat(dm("ana"), "me", "")), "ana");
    f.activity(Activity::Voted, &poll_by("me", "Where?"), "ana");
    f.activity(Activity::PollEnded, &poll_by("bo", "Where?"), "bo");
    assert_eq!(
        f.shown(),
        [
            "Climbing | Ana Lima reacted 👍 to: Where to eat?",
            "Ana Lima | Ana Lima reacted ❤️ to: the end: ▒▒▒▒",
            "Climbing | Ana Lima voted in the poll \"Where?\"",
            "Climbing | 📊 Bo Chen ended the poll: Where?"
        ]
    );
}

#[test]
fn nothing_is_said_of_the_users_own_doing_or_of_others_among_themselves() {
    let f = Fixture::new();
    f.activity(reacted("👍"), &from("me", ""), "me");
    f.activity(Activity::Voted, &poll_by("me", "?"), "me");
    f.activity(reacted("👍"), &from("bo", ""), "ana");
    let gone = Message {
        deleted: true,
        ..poll_by("me", "?")
    };
    f.activity(Activity::Voted, &gone, "ana");
    f.activity(reacted("👍"), &gone, "ana");
    f.activity(Activity::Voted, &from("me", "no poll"), "ana");
    f.open_walks();
    f.activity(reacted("👍"), &from("me", ""), "ana");
    assert!(f.shown().is_empty());
}

// Taking them down

#[test]
fn a_reaction_taken_back_or_replaced_takes_its_notification_down() {
    let f = Fixture::new();
    let mine = from("me", "Where to eat?");
    f.activity(reacted("👍"), &mine, "ana");
    f.activity(taken_back(), &mine, "bo");
    let other = Message {
        id: from("bo", "").id,
        ..mine.clone()
    };
    f.activity(taken_back(), &other, "ana");
    assert_eq!(f.closed(), 0, "someone else's, or of another message");
    // However late the news of it comes.
    f.activity_dated(taken_back(), &mine, "ana", false, Some(NOW - 5));
    assert_eq!(f.closed(), 1);
    f.activity(taken_back(), &mine, "ana");
    assert_eq!(f.closed(), 0);

    f.activity(reacted("👍"), &mine, "ana");
    f.activity(reacted("❤️"), &mine, "ana");
    assert_eq!(f.closed(), 1);
    // A message's is not about who reacted to it.
    f.arrive(from("ana", "hello"));
    f.activity(taken_back(), &from("ana", "hello"), "ana");
    assert_eq!(f.closed(), 0);
}

#[test]
fn it_goes_once_the_chat_is_read_that_far() {
    let f = Fixture::new();
    f.read_to(&walks(), 3.0);
    f.arrive(Message {
        seq: Seq::new(7.0),
        ..from("ana", "hello")
    });
    f.read_to(&dm("ana"), 50.0);
    f.read_to(&walks(), 6.0);
    assert_eq!(f.closed(), 0);
    f.read_to(&walks(), 7.0);
    assert_eq!(f.closed(), 1);
    f.read_to(&walks(), 8.0);
    assert_eq!(f.closed(), 0);
    // Read further already when it came: only reading on takes it down.
    f.arrive(Message {
        seq: Seq::new(7.0),
        ..from("ana", "hello")
    });
    f.read_to(&dm("ana"), 60.0);
    assert_eq!(f.closed(), 0);
    // One without a place in the chat can't be passed.
    f.arrive(from("ana", "hello"));
    f.read_to(&walks(), 9.0);
    assert_eq!(f.closed(), 0);
}

#[test]
fn the_end_of_a_poll_is_read_with_the_line_about_it() {
    let f = Fixture::new();
    let line = Message {
        seq: Seq::new(12.0),
        ..from("bo", "")
    };
    let conversations = &f.app.stores.conversations;
    conversations.update(|c| c.note_latest(Rc::new(line)));
    f.activity(Activity::PollEnded, &poll_by("bo", "?"), "bo");
    f.read_to(&walks(), 11.0);
    assert_eq!(f.closed(), 0);
    f.read_to(&walks(), 12.0);
    assert_eq!(f.closed(), 1);
}

#[test]
fn reactions_and_votes_go_once_they_were_seen() {
    let f = Fixture::new();
    let local = &f.app.stores.local;
    let note = |at| local.update(|l| l.note_unread_activity(&walks(), at));
    let see = |at| local.update(|l| l.drop_unread_activity(at));
    for what in [reacted("👍"), Activity::Voted] {
        note(NOW);
        f.activity(what, &poll_by("me", "?"), "ana");
        note(NOW + 9);
        see(NOW + 9);
        f.read_to(&walks(), 99.0);
        assert_eq!(f.closed(), 0);
        see(NOW);
        assert_eq!(f.closed(), 1);
    }
    // Noted as unread only after it was announced.
    f.activity(reacted("👍"), &from("me", ""), "ana");
    note(NOW + 1);
    assert_eq!(f.closed(), 0);
    note(NOW);
    see(NOW);
    assert_eq!(f.closed(), 1);
}

#[test]
fn it_goes_with_its_message() {
    let f = Fixture::new();
    f.arrive(from("ana", "hello"));
    f.news.emit(&News::Removed(Rc::new(from("bo", ""))));
    assert_eq!(f.closed(), 0);
    f.news.emit(&News::Removed(Rc::new(from("ana", ""))));
    assert_eq!(f.screen.closed.take(), ["snowdrop:group:walks"]);
}

#[test]
fn stopping_takes_everything_down_and_starting_again_starts_anew() {
    let mut f = Fixture::new();
    f.arrive(from("ana", "one"));
    f.arrive(in_chat(dm("ana"), "ana", "two"));
    f.service.stop();
    assert_eq!(f.closed(), 2);
    f.shown();
    f.arrive(from("ana", "three"));
    assert!(f.shown().is_empty());
    f.time.advance(std::time::Duration::from_secs(1));
    f.service.start();
    f.arrive_dated(from("ana", "four"), true, Some(NOW + 999));
    f.arrive_dated(from("ana", "five"), true, Some(NOW + 1000));
    assert_eq!(f.shown(), ["Climbing | Ana Lima: five"]);
    // Started already: nothing changes.
    f.service.start();
    f.service.stop();
    assert_eq!(f.closed(), 1);
}

#[test]
fn a_sample_says_whether_anything_shows_it() {
    let mut f = Fixture::new();
    let sample = f.service.test();
    assert!(f.time.block_on(sample));
    f.screen.is_missing.set(true);
    let sample = f.service.test();
    assert!(!f.time.block_on(sample));
    assert_eq!(f.shown().len(), 2);
}
