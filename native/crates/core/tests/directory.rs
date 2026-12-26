//! Which chats are listed, and which only look as if they should be.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

use std::rc::Rc;

use snowdrop_core::backend::Feature;
use snowdrop_core::services::App;
use snowdrop_core::services::directory::Directory;
use snowdrop_core::stores::conversations::Unread;
use snowdrop_core::stores::ui::Place;
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_core::{Error, ErrorKind};
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::{ConversationKind, Millis};
use snowdrop_domain::message_requests::MessageRequestState::{Accepted, Request};
use snowdrop_domain::{ConversationId, Message, Seq};

const NOW: Millis = 1_000_000;

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    directory: Directory,
}

fn direct(peer: &str) -> Conversation {
    Conversation::direct(&"me".into(), &peer.into(), peer)
}

fn group(name: &str) -> Conversation {
    Conversation {
        id: ConversationId::group(name),
        kind: ConversationKind::Group,
        ..direct(name)
    }
}

fn archived(peer: &str) -> Conversation {
    Conversation {
        history_has_messages: true,
        ..direct(peer)
    }
}

impl Fixture {
    fn new() -> Self {
        let time = TestRuntime::starting_at(NOW);
        let backend = FakeBackend::new(contact("me"), [Feature::HistoryArchive]);
        let app = app(&time, &backend);
        app.stores.session.update(|s| s.me = Some(contact("me")));
        let directory = Directory::new(Rc::clone(&app));
        Self {
            time,
            backend,
            app,
            directory,
        }
    }

    /// The list after another listing that answers with `chats`.
    fn list(&mut self, chats: Vec<Conversation>) -> Vec<String> {
        self.backend.conversations.once(Ok(chats));
        self.directory.refresh();
        self.time.settle();
        self.listed()
    }

    fn listed(&self) -> Vec<String> {
        let conversations = self.app.stores.conversations.get();
        conversations.all().map(|c| c.id.to_string()).collect()
    }

    fn store(&mut self, chat: &Conversation) {
        let message = Message::new(chat.id.clone(), "ana".into(), 1);
        let store = self
            .app
            .archive
            .run(move |h| h.upsert(message, |_, new| new));
        self.time.block_on(store).unwrap();
    }
}

#[test]
fn a_listing_shows_groups_and_people_with_a_message() {
    let mut f = Fixture::new();
    f.store(&direct("ana"));
    let unreadable = Conversation {
        history_unreadable: true,
        ..direct("eve")
    };
    let all = vec![
        direct("ana"),
        direct("bo"),
        group("walks"),
        archived("cyd"),
        unreadable,
        direct("dan"),
    ];
    let ui = &f.app.stores.ui;
    ui.update(|u| u.remember_conversation(&direct("dan").id, Place::Home));
    assert_eq!(
        f.list(all),
        ["dm:ana", "group:walks", "dm:cyd", "dm:eve", "dm:dan"]
    );
}

#[test]
fn a_deleted_chat_stays_out() {
    let mut f = Fixture::new();
    f.app
        .stores
        .local
        .update(|l| l.mark_deleted(&group("walks").id, NOW));
    assert!(f.list(vec![group("walks")]).is_empty());
    f.directory.changed(group("walks"));
    assert!(f.listed().is_empty());
}

#[test]
fn a_change_alone_lists_no_stranger_until_they_wrote() {
    let f = Fixture::new();
    f.directory.changed(direct("ana"));
    f.directory.changed(group("walks"));
    assert_eq!(f.listed(), ["group:walks"]);
    f.directory.note_real(&direct("ana").id);
    f.directory.changed(direct("ana"));
    assert_eq!(f.listed(), ["group:walks", "dm:ana"]);
}

#[test]
fn a_seeded_chat_without_a_message_goes_but_its_count_waits_for_it() {
    let f = Fixture::new();
    let (stale, real) = (direct("ana"), direct("bo"));
    let unread = Unread {
        count: 2,
        mentions: 1,
    };
    f.app.stores.conversations.update(|c| {
        c.upsert_many([stale.clone(), real.clone()]);
        c.set_unread(&stale.id, unread);
        c.set_read_cursors([(stale.id.clone(), Seq::from(4))]);
    });
    let dropped = f
        .directory
        .drop_stale(&[(stale.clone(), false), (real, true)]);
    assert_eq!(dropped, std::slice::from_ref(&stale.id));
    assert_eq!(f.listed(), ["dm:bo"]);
    let conversations = f.app.stores.conversations.get();
    assert_eq!(conversations.unread(&stale.id), unread);
    assert_eq!(conversations.read_cursor(&stale.id), Some(Seq::from(4)));
}

#[test]
fn listings_asked_for_meanwhile_become_one() {
    let mut f = Fixture::new();
    let answer = f.backend.conversations.held();
    f.directory.refresh();
    f.time.settle();
    f.directory.refresh();
    f.directory.refresh();
    answer.send(Ok(Vec::new())).unwrap();
    f.time.settle();
    assert_eq!(f.backend.take_asked(), ["conversations", "conversations"]);
    f.backend
        .conversations
        .once(Err(Error::new(ErrorKind::Timeout, "")));
    f.directory.refresh();
    f.time.settle();
    // One that failed does not end it.
    assert_eq!(f.list(vec![group("walks")]), ["group:walks"]);
}

#[test]
fn a_change_made_while_a_listing_was_on_its_way_stays() {
    let mut f = Fixture::new();
    f.list(vec![group("walks"), group("books")]);
    let answer = f.backend.conversations.held();
    f.directory.refresh();
    f.time.settle();
    f.directory.changed(Conversation {
        title: "Long walks".into(),
        ..group("walks")
    });
    let older = Conversation {
        title: "Old books".into(),
        ..group("books")
    };
    answer.send(Ok(vec![group("walks"), older])).unwrap();
    f.time.settle();
    let title = |f: &Fixture, chat| {
        f.app
            .stores
            .conversations
            .get()
            .get(&group(chat).id)
            .unwrap()
            .title
            .clone()
    };
    assert_eq!(title(&f, "walks"), "Long walks");
    assert_eq!(title(&f, "books"), "Old books");
    // The next listing was asked for after it, and counts.
    f.list(vec![group("walks")]);
    assert_eq!(title(&f, "walks"), "walks");
}

#[test]
fn a_strangers_message_lists_them_at_once_and_asks_for_the_rest() {
    let mut f = Fixture::new();
    let message = Message::new(direct("ana").id, "ana".into(), 77);
    f.directory.note_real(&message.conversation_id);
    f.directory.found_by(&message);
    {
        let chat = f
            .app
            .stores
            .conversations
            .get()
            .get(&message.conversation_id)
            .cloned()
            .unwrap();
        assert_eq!((&*chat.title, chat.last_activity_at), ("ana", 77));
        assert!(
            !f.app
                .stores
                .contacts
                .get()
                .get(&"ana".into())
                .unwrap()
                .color
                .is_empty()
        );
    }
    f.time.settle();
    assert_eq!(f.backend.take_asked(), ["conversations"]);
    // A group is not made up.
    f.directory
        .found_by(&Message::new(group("walks").id, "ana".into(), 78));
    assert_eq!(f.listed(), ["dm:ana"]);
}

#[test]
fn a_chat_the_user_began_on_the_phone_is_accepted_once_the_archive_says_so() {
    let mut f = Fixture::new();
    for peer in ["ana", "bo", "cyd"] {
        f.app.stores.contacts.update(|c| c.upsert(contact(peer)));
    }
    f.backend.archive_has_outgoing.once(Ok(true));
    f.backend.archive_has_outgoing.once(Ok(false));
    f.backend
        .archive_has_outgoing
        .once(Err(Error::new(ErrorKind::Io, "")));
    let all = ["ana", "bo", "cyd"].map(archived).to_vec();
    f.list(all.clone());
    let state = |f: &Fixture, peer| f.app.request_state(&direct(peer).id);
    assert_eq!(
        [state(&f, "ana"), state(&f, "bo"), state(&f, "cyd")],
        [Accepted, Request, Request]
    );
    f.backend.take_asked();
    // Only the one that failed is asked about again.
    f.backend.archive_has_outgoing.once(Ok(true));
    f.list(all);
    assert_eq!(
        f.backend.take_asked(),
        ["conversations", "wrote in dm:cyd?"]
    );
    assert_eq!(state(&f, "cyd"), Accepted);
}

#[test]
fn chats_from_before_message_requests_are_accepted_once() {
    let f = Fixture::new();
    f.app
        .stores
        .conversations
        .update(|c| c.upsert_many([direct("ana"), direct("bo")]));
    f.directory.accept_known(&[direct("ana").id]);
    f.directory.accept_known(&[direct("bo").id]);
    assert_eq!(f.app.request_state(&direct("ana").id), Accepted);
    assert_eq!(f.app.request_state(&direct("bo").id), Request);
}

#[test]
fn a_stop_ends_a_listing_and_the_next_can_begin() {
    let mut f = Fixture::new();
    let answer = f.backend.conversations.held();
    f.directory.refresh();
    f.time.settle();
    f.directory.stop();
    f.time.settle();
    assert!(answer.is_canceled());
    assert_eq!(f.list(vec![group("walks")]), ["group:walks"]);
}
