//! Connecting, staying connected, the first sync, and events reaching whoever applies them.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use snowdrop_core::backend::{
    ArchiveState, DeletedForMe, Edited, Event, Feature, Features, HistoryPage, MessageRef,
    PhonePrivacy, ReceiptKind,
};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::records::{MemoryRecords, Records};
use snowdrop_core::services::App;
use snowdrop_core::services::account_snapshot::AccountSnapshot;
use snowdrop_core::services::attachment_cleanup::AttachmentCleanup;
use snowdrop_core::services::catch_up::{CEILING, QUIET, SIGNALLED_CEILING};
use snowdrop_core::services::deleted_messages::DeletedMessages;
use snowdrop_core::services::identities::IdentityService;
use snowdrop_core::services::inbox::News;
use snowdrop_core::services::post_connect::{PostConnect, Stage};
use snowdrop_core::services::sync::{Parts, Sync};
use snowdrop_core::stores::privacy::PhonePrivacyState;
use snowdrop_core::stores::session::{BackfillStatus, Phase};
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{ConnectionStatus, Conversation};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Attachment, MessageStatus, Reaction};
use snowdrop_domain::time::HOUR;
use snowdrop_domain::{ConversationId, Message, MessageId, Seq};
use snowdrop_history::Batch;

const NOW: Millis = 1_000_000_000;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn chat() -> ConversationId {
    ConversationId::group("walks")
}

fn group(id: &str) -> Conversation {
    Conversation {
        member_ids: vec!["me".into(), "ana".into()],
        ..common::group(id)
    }
}

fn message(author: &str, sent_at: Millis) -> Message {
    Message {
        body: "hello".into(),
        status: if author == "me" {
            MessageStatus::Sent
        } else {
            MessageStatus::Read
        },
        ..Message::new(chat(), author.into(), sent_at)
    }
}

fn arrival(message: Message) -> Event {
    Event::Message {
        message: Box::new(message),
        server_at: None,
    }
}

fn failure(kind: ErrorKind) -> Error {
    Error::new(kind, "down")
}

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    deleted: DeletedMessages,
    snapshot: AccountSnapshot,
    steps: PostConnect,
    sync: Sync,
    /// The messages told, and whether announcing was held back then.
    told: Rc<RefCell<Vec<(MessageId, bool, bool)>>>,
}

impl Fixture {
    fn new(features: &[Feature]) -> Self {
        Self::random(features, 0.0)
    }

    fn random(features: &[Feature], random: f64) -> Self {
        let time = TestRuntime::starting_at(NOW);
        let backend = FakeBackend::new(contact("me"), features.iter().copied());
        backend.contacts.always(Ok(vec![contact("ana")]));
        backend.conversations.always(Ok(vec![group("walks")]));
        let app = app(&time, &backend);
        // Elsewhere, so that what arrives stays unread.
        app.stores.ui.update(|u| u.set_window_focused(false));
        let records: Rc<dyn Records> = Rc::new(MemoryRecords::default());
        let deleted =
            DeletedMessages::new(Rc::clone(&records), || "demo".into(), time.runtime.clone());
        let snapshot = AccountSnapshot::new(&app.stores, records, || "demo".into());
        let steps = PostConnect::default();
        let parts = Parts {
            early: Rc::default(),
            deleted: deleted.clone(),
            cleanup: AttachmentCleanup::new(Rc::clone(&app)),
            identities: IdentityService::new(Rc::clone(&app)),
            snapshot: snapshot.clone(),
            steps: steps.clone(),
        };
        let sync = Sync::new(Rc::clone(&app), parts, move || random);
        let told: Rc<RefCell<Vec<_>>> = Rc::default();
        let (into, session) = (Rc::clone(&told), app.stores.session.clone());
        let telling = sync.news().subscribe(move |news| {
            if let News::Message { message, live, .. } = news {
                let held = session.get().is_catching_up();
                into.borrow_mut().push((message.id.clone(), *live, held));
            }
        });
        std::mem::forget(telling);
        Self {
            time,
            backend,
            app,
            deleted,
            snapshot,
            steps,
            sync,
            told,
        }
    }

    /// Connected, and done catching up.
    fn ready(features: &[Feature]) -> Self {
        let mut f = Self::new(features);
        f.start().unwrap();
        if f.app.can(Feature::OrderedCatchingUp) {
            f.emit(&Event::CaughtUp(None));
        }
        f.advance(QUIET);
        assert!(!f.catching_up());
        f.backend.take_asked();
        f
    }

    fn start(&mut self) -> snowdrop_core::Result<()> {
        let done = self.time.block_on(self.sync.start());
        self.time.settle();
        done
    }

    fn stop(&mut self) {
        let sync = self.sync.clone();
        self.time.block_on(async move { sync.stop().await });
    }

    fn emit(&mut self, event: &Event) {
        self.backend.events.emit(event);
        self.time.settle();
    }

    fn deliver(&mut self, message: Message) {
        self.emit(&arrival(message));
    }

    fn advance(&mut self, by: Duration) {
        self.time.advance(by);
    }

    /// How often it connected since this was last asked.
    fn connects(&self) -> usize {
        let asked = self.backend.take_asked();
        asked.iter().filter(|a| *a == "connect").count()
    }

    fn link(&self) -> ConnectionStatus {
        self.app.stores.session.get().link()
    }

    fn phase(&self) -> Phase {
        self.app.stores.session.get().phase()
    }

    fn error(&self) -> Option<ErrorKind> {
        self.app.stores.session.get().error().map(|e| e.kind)
    }

    fn retrying(&self) -> bool {
        self.app.stores.session.get().retrying
    }

    fn catching_up(&self) -> bool {
        self.app.stores.session.get().is_catching_up()
    }

    fn unread(&self) -> usize {
        let unread = self.app.stores.conversations.get().unread(&chat());
        usize::try_from(unread.count).unwrap()
    }

    fn lists(&self, chat: &ConversationId) -> bool {
        self.app.stores.conversations.get().get(chat).is_some()
    }

    fn put(&mut self, messages: Vec<Message>) {
        let store = self
            .app
            .archive
            .run(move |h| h.upsert_many(messages, Batch::Newer, |old, _| old.clone()));
        self.time.block_on(store).unwrap();
    }

    fn stored(&mut self, id: &MessageId) -> Option<Message> {
        let id = id.clone();
        let get = self.app.archive.run(move |h| h.get(&id));
        self.time.block_on(get).unwrap()
    }

    fn cursor(&mut self) -> Option<Seq> {
        let get = self
            .app
            .archive
            .run(snowdrop_history::History::read_cursors);
        self.time.block_on(get).unwrap().get(&chat()).copied()
    }
}

// The first sync

#[test]
fn a_first_sync_fills_the_stores() {
    let mut f = Fixture::new(&[]);
    f.start().unwrap();
    assert_eq!(
        (f.link(), f.phase()),
        (ConnectionStatus::Online, Phase::Ready)
    );
    let stores = &f.app.stores;
    assert_eq!(stores.session.get().self_id(), Some(&"me".into()));
    assert!(stores.contacts.get().get(&"ana".into()).is_some());
    assert!(stores.contacts.get().get(&"me".into()).is_some());
    assert!(f.lists(&chat()));
}

#[test]
fn a_chat_seen_for_the_first_time_gets_its_newest_messages_read_as_far_as_on_the_phone() {
    let mut f = Fixture::new(&[Feature::History]);
    f.backend.history.always(Ok(HistoryPage {
        messages: (1..=3).map(|n| message("ana", n)).collect(),
        has_more_before: false,
        read_up_to: Some(1),
    }));
    f.start().unwrap();
    assert_eq!(f.unread(), 2);
    let last = f
        .app
        .stores
        .conversations
        .get()
        .last_message(&chat())
        .cloned();
    assert_eq!(last.unwrap().sent_at, 3);
    // Asked for once: next time there is something stored.
    f.stop();
    f.backend.take_asked();
    f.start().unwrap();
    let asked = f.backend.take_asked();
    assert!(!asked.iter().any(|a| a.starts_with("history")), "{asked:?}");
    assert_eq!(f.unread(), 2);
}

#[test]
fn a_phone_that_read_nothing_of_it_leaves_all_of_it_unread() {
    let mut f = Fixture::new(&[Feature::History]);
    f.backend.history.always(Ok(HistoryPage {
        messages: (5..=6).map(|n| message("ana", n)).collect(),
        has_more_before: false,
        read_up_to: Some(1),
    }));
    f.start().unwrap();
    assert_eq!(f.unread(), 2);
}

#[test]
fn an_archive_that_cannot_be_read_leaves_the_chat_without_it() {
    let mut f = Fixture::new(&[Feature::History]);
    f.backend.history.always(Err(failure(ErrorKind::Internal)));
    f.start().unwrap();
    assert!(f.lists(&chat()));
}

#[test]
fn a_chat_deleted_while_its_history_was_fetched_gets_none_of_it() {
    let mut f = Fixture::new(&[Feature::History]);
    let answer = f.backend.history.held();
    let starting = f.sync.start();
    f.time.settle();
    f.app.stores.local.update(|l| l.mark_deleted(&chat(), NOW));
    let theirs = message("ana", 1);
    let page = HistoryPage {
        messages: vec![theirs.clone()],
        ..HistoryPage::default()
    };
    answer.send(Ok(page)).unwrap();
    f.time.block_on(starting).unwrap();
    assert_eq!(f.stored(&theirs.id), None);
}

#[test]
fn messages_deleted_here_do_not_come_back_with_the_history() {
    let mut f = Fixture::new(&[Feature::History]);
    let (gone, stays) = (message("ana", 1), message("ana", 2));
    f.deleted.add_messages(std::slice::from_ref(&gone.id));
    f.backend.history.always(Ok(HistoryPage {
        messages: vec![gone.clone(), stays.clone()],
        ..HistoryPage::default()
    }));
    f.start().unwrap();
    assert_eq!(f.stored(&gone.id), None);
    assert!(f.stored(&stays.id).is_some());
}

#[test]
fn what_was_stored_before_counts_as_read_where_nothing_else_is_known() {
    let mut f = Fixture::new(&[]);
    f.put(vec![message("ana", 1), message("ana", 2)]);
    f.start().unwrap();
    assert_eq!(f.unread(), 0);
    assert!(f.cursor().is_some_and(|c| c > Seq::from(0)));
}

#[test]
fn countdowns_started_elsewhere_are_taken_over_and_nothing_expired_is_shown() {
    let mut f = Fixture::new(&[Feature::HistoryArchive]);
    let timed = |sent_at| Message {
        history_cursor: Some(format!("snapshot:{sent_at}")),
        expires_after_read_ms: Some(5_000),
        ..message("ana", sent_at)
    };
    let expired = Message {
        expires_at: Some(NOW - 1),
        ..message("ana", 4)
    };
    let all: Vec<_> = (1..=3).map(timed).chain([expired]).collect();
    let ids: Vec<_> = all.iter().map(|m| m.id.clone()).collect();
    f.put(all);
    f.backend.archive_id.always(Ok(Some("snapshot".to_owned())));
    let state = |at: usize, expires_at, unavailable| ArchiveState {
        id: ids[at].clone(),
        expires_at,
        unavailable,
    };
    f.backend.archive_state.always(Ok(vec![
        state(0, None, true),
        state(1, Some(NOW + 1_000), false),
        state(2, None, false),
    ]));
    f.start().unwrap();
    let asked = f.backend.take_asked();
    let count = |what: &str| asked.iter().filter(|a| a.starts_with(what)).count();
    assert_eq!((count("ask countdowns"), count("start countdowns")), (1, 0));
    assert_eq!(f.stored(&ids[0]), None);
    assert_eq!(f.stored(&ids[3]), None);
    let started = f.stored(&ids[1]).unwrap();
    assert_eq!(
        (started.expires_at, started.expires_after_read_ms),
        (Some(NOW + 1_000), None)
    );
    let waiting = f.stored(&ids[2]).unwrap();
    assert_eq!(
        (waiting.expires_at, waiting.expires_after_read_ms),
        (None, Some(5_000))
    );
}

#[test]
fn a_chat_archived_on_the_phone_is_archived_here_unless_something_was_set_here() {
    let archived = |id| Conversation {
        history_archived: true,
        ..group(id)
    };
    let mut f = Fixture::new(&[]);
    let listed = vec![archived("walks"), archived("books")];
    f.backend.conversations.always(Ok(listed));
    let books = ConversationId::group("books");
    f.app.stores.local.update(|l| l.set_archived(&books, false));
    f.start().unwrap();
    let local = f.app.stores.local.get();
    assert!(local.conversation(&chat()).unwrap().archived);
    assert!(!local.conversation(&books).unwrap().archived);
}

#[test]
fn an_empty_direct_chat_is_dropped_unless_the_archive_has_some_of_it_or_it_is_open() {
    let mut f = Fixture::new(&[]);
    let listed = vec![
        common::direct("stale"),
        Conversation {
            history_has_messages: true,
            ..common::direct("archived")
        },
        common::direct("open"),
    ];
    f.backend.conversations.always(Ok(listed));
    let id = |who: &str| ConversationId::direct(&who.into());
    f.app
        .stores
        .ui
        .update(|u| u.select_conversation(&id("open"), None));
    f.start().unwrap();
    assert!(!f.lists(&id("stale")));
    let cursor = |who| f.app.stores.conversations.get().read_cursor(&id(who));
    assert_eq!((cursor("stale"), cursor("open").is_some()), (None, true));
    assert!(f.lists(&id("archived")) && f.lists(&id("open")));
}

#[test]
fn a_contact_announced_during_the_first_sync_is_newer_than_the_listing() {
    let mut f = Fixture::new(&[]);
    let listed = f.backend.contacts.held();
    let starting = f.sync.start();
    f.time.settle();
    let renamed = Contact {
        name: "Ana B.".into(),
        ..contact("ana")
    };
    f.emit(&Event::ContactUpdated(Box::new(renamed)));
    listed.send(Ok(vec![contact("ana")])).unwrap();
    f.time.block_on(starting).unwrap();
    let contacts = f.app.stores.contacts.get();
    assert_eq!(contacts.get(&"ana".into()).unwrap().name, "Ana B.");
}

#[test]
fn a_new_chat_moves_up_to_its_newest_message_and_one_the_user_wrote_in_is_accepted() {
    let mut f = Fixture::new(&[Feature::History]);
    f.backend.history.always(Ok(HistoryPage {
        messages: vec![message("ana", 1), message("me", 7)],
        ..HistoryPage::default()
    }));
    f.start().unwrap();
    let conversations = f.app.stores.conversations.get();
    assert_eq!(conversations.get(&chat()).unwrap().last_activity_at, 7);
    assert!(f.app.stores.local.get().accepted_here(&chat()));
}

#[test]
fn the_chats_known_before_there_were_requests_stay_accepted() {
    let mut f = Fixture::new(&[]);
    let known = |h: &mut snowdrop_history::History| h.set_read_cursor(&chat(), Seq::from(1));
    let known = f.app.archive.run(known);
    f.time.block_on(known).unwrap();
    f.backend
        .conversations
        .always(Ok(vec![group("walks"), group("books")]));
    f.start().unwrap();
    let local = f.app.stores.local.get();
    assert!(local.accepted_here(&chat()));
    assert!(!local.accepted_here(&ConversationId::group("books")));
}

#[test]
fn the_archive_is_asked_whether_the_user_wrote_in_a_chat_that_looks_like_a_request() {
    let mut f = Fixture::new(&[Feature::HistoryArchive]);
    let ana = Conversation {
        history_has_messages: true,
        member_ids: vec!["me".into(), "ana".into()],
        ..common::direct("ana")
    };
    f.backend.conversations.always(Ok(vec![ana]));
    f.start().unwrap();
    let asked = f.backend.take_asked();
    assert!(asked.contains(&"wrote in dm:ana?".to_owned()), "{asked:?}");
}

// The gate

#[test]
fn events_wait_for_the_first_sync_and_count_as_unread_but_not_as_live() {
    let mut f = Fixture::new(&[]);
    let listed = f.backend.conversations.held();
    let starting = f.sync.start();
    f.time.settle();
    f.deliver(message("ana", NOW + 1));
    assert!(f.told.borrow().is_empty());
    listed.send(Ok(vec![group("walks")])).unwrap();
    f.time.block_on(starting).unwrap();
    f.time.settle();
    assert_eq!(f.unread(), 1);
    f.advance(QUIET);
    f.deliver(message("ana", NOW + 2));
    let live: Vec<_> = f.told.borrow().iter().map(|t| t.1).collect();
    assert_eq!(live, [false, true]);
}

#[test]
fn what_arrived_during_a_failed_start_is_applied_once_one_succeeds() {
    let mut f = Fixture::new(&[]);
    let listed = f.backend.contacts.held();
    let starting = f.sync.start();
    f.time.settle();
    let during = message("ana", NOW + 1);
    f.deliver(during.clone());
    listed.send(Err(failure(ErrorKind::Config))).unwrap();
    f.time.block_on(starting).unwrap_err();
    assert_eq!(f.stored(&during.id), None);
    f.start().unwrap();
    assert!(f.stored(&during.id).is_some());
    assert_eq!(f.unread(), 1);
}

#[test]
fn a_stop_forgets_what_a_failed_start_kept() {
    let mut f = Fixture::new(&[]);
    let listed = f.backend.contacts.held();
    let starting = f.sync.start();
    f.time.settle();
    f.deliver(message("ana", NOW + 1));
    listed.send(Err(failure(ErrorKind::Config))).unwrap();
    f.time.block_on(starting).unwrap_err();
    f.stop();
    f.start().unwrap();
    assert_eq!(f.unread(), 0);
}

#[test]
fn a_checkpoint_is_acknowledged_after_all_before_it_is_stored() {
    let mut f = Fixture::ready(&[]);
    let theirs = message("ana", NOW + 1);
    f.backend.events.emit(&arrival(theirs.clone()));
    f.backend.events.emit(&Event::Checkpoint("9".into()));
    assert!(f.backend.take_asked().is_empty());
    f.time.settle();
    assert!(f.stored(&theirs.id).is_some());
    let asked = f.backend.take_asked();
    assert!(asked.contains(&"acknowledge 9".to_owned()), "{asked:?}");
}

#[test]
fn a_batch_told_a_second_time_changes_and_announces_nothing() {
    let mut f = Fixture::ready(&[]);
    let own = message("me", NOW + 1);
    f.deliver(own.clone());
    let to = |m: &Message| MessageRef {
        author: m.author_id.clone(),
        sent_at: m.sent_at,
    };
    let [plain, edited, deleted] = [2, 3, 4].map(|n| message("ana", NOW + n));
    let timed = Message {
        expires_at: Some(NOW + HOUR),
        ..message("ana", NOW + 5)
    };
    let all = [&own, &plain, &edited, &deleted, &timed].map(|m| m.id.clone());
    let batch = vec![
        arrival(plain),
        arrival(edited.clone()),
        arrival(deleted.clone()),
        arrival(timed),
        Event::Edited(Box::new(Edited {
            chat: chat(),
            target: to(&edited),
            body: "edited".into(),
            ranges: Vec::new(),
            edited_at: NOW + 6,
            server_at: None,
            previews: Vec::new(),
        })),
        Event::Deleted {
            chat: chat(),
            target: to(&deleted),
            by_admin: None,
        },
        Event::Reaction {
            chat: chat(),
            target: to(&own),
            reaction: Reaction {
                emoji: "👍".into(),
                author_id: "ana".into(),
                at: NOW + 7,
            },
            remove: false,
            server_at: None,
        },
        Event::Receipt {
            from: "ana".into(),
            sent_ats: vec![own.sent_at],
            kind: ReceiptKind::Read,
        },
    ];
    let news: Rc<RefCell<Vec<String>>> = Rc::default();
    let into = Rc::clone(&news);
    let _news = f.sync.news().subscribe(move |news| {
        let told = match news {
            News::Message { message, .. } => format!("message {}", message.id),
            News::Activity { message, .. } => format!("activity {}", message.id),
            News::Removed(message) => format!("removed {}", message.id),
        };
        into.borrow_mut().push(told);
    });
    let mut seen = Vec::new();
    for _ in 0..2 {
        for event in &batch {
            f.backend.events.emit(event);
        }
        f.time.settle();
        let stored: Vec<_> = all.iter().map(|id| f.stored(id)).collect();
        seen.push((stored, f.unread(), news.take()));
    }
    assert_eq!(seen[0].0[2].as_ref().unwrap().body, "edited");
    assert!(seen[0].0[3].as_ref().unwrap().deleted);
    assert_eq!(seen[0].2.len(), 6, "{:?}", seen[0].2);
    // A removal only takes back what was announced, which it may do twice.
    assert_eq!(seen[1].2, [format!("removed {}", deleted.id)]);
    assert_eq!((&seen[0].0, seen[0].1), (&seen[1].0, seen[1].1));
}

#[test]
fn each_event_reaches_whoever_applies_it() {
    let mut f = Fixture::ready(&[]);
    let target = |sent_at| MessageRef {
        author: "ana".into(),
        sent_at,
    };
    for n in 1..=3 {
        f.deliver(message("ana", NOW + n));
    }
    assert_eq!(f.unread(), 3);
    f.emit(&Event::ReadElsewhere {
        messages: vec![target(NOW + 1)],
        at: None,
    });
    assert_eq!(f.unread(), 2);

    f.emit(&Event::DeletedForMe(Box::new(DeletedForMe {
        messages: vec![(chat(), target(NOW + 3))],
        ..DeletedForMe::default()
    })));
    let deleted = target(NOW + 3).id();
    assert_eq!(f.stored(&deleted), None);
    assert!(f.deleted.is_tombstoned(&deleted));
    let newest = f
        .app
        .stores
        .conversations
        .get()
        .last_message(&chat())
        .cloned();
    assert_eq!(newest.unwrap().sent_at, NOW + 2);
    // Told again, as after a reconnect, it stays deleted.
    f.deliver(message("ana", NOW + 3));
    assert_eq!(f.stored(&deleted), None);

    let renamed = Conversation {
        title: "Long walks".into(),
        ..group("walks")
    };
    f.emit(&Event::ConversationUpdated(Box::new(renamed)));
    let title = |f: &Fixture| {
        let conversations = f.app.stores.conversations.get();
        conversations.get(&chat()).unwrap().title.clone()
    };
    assert_eq!(title(&f), "Long walks");
}

#[test]
fn a_safety_number_marked_on_the_phone_leaves_its_line() {
    let mut f = Fixture::ready(&[]);
    let ana = common::direct("ana");
    let id = ana.id.clone();
    f.app.stores.conversations.update(|c| c.upsert(ana));
    f.emit(&Event::IdentityMarked {
        contact: "ana".into(),
        verified: true,
        at: NOW + 1,
    });
    let count = f.app.archive.run(move |h| h.count(&id));
    assert_eq!(f.time.block_on(count).unwrap(), 1);
}

#[test]
fn a_message_past_its_time_goes_by_itself_and_is_told() {
    let mut f = Fixture::ready(&[Feature::AttachmentDelete]);
    let timed = Message {
        attachments: vec![Attachment {
            id: "a1.jpg".into(),
            ..Attachment::default()
        }],
        expires_at: Some(NOW + 60_000),
        ..message("ana", NOW + 1)
    };
    let removed: Rc<RefCell<Vec<MessageId>>> = Rc::default();
    let into = Rc::clone(&removed);
    let _news = f.sync.news().subscribe(move |news| {
        if let News::Removed(message) = news {
            into.borrow_mut().push(message.id.clone());
        }
    });
    f.deliver(timed.clone());
    f.backend.take_asked();
    f.advance(ms(120_000));
    assert_eq!(f.stored(&timed.id), None);
    let asked = f.backend.take_asked();
    assert!(asked.iter().any(|a| a.contains("a1.jpg")), "{asked:?}");
    // Remembered past this run, too.
    assert!(f.deleted.is_tombstoned(&timed.id));
    assert_eq!(*removed.borrow(), std::slice::from_ref(&timed.id));
    f.deliver(Message {
        expires_at: None,
        ..timed.clone()
    });
    assert_eq!(f.stored(&timed.id), None);
}

#[test]
fn a_message_deleted_here_is_not_taken_in_again() {
    let mut f = Fixture::ready(&[]);
    let gone = message("ana", NOW + 1);
    f.deleted.add_messages(std::slice::from_ref(&gone.id));
    f.deliver(gone.clone());
    assert_eq!(f.stored(&gone.id), None);
}

// Failing, trying again, stopping

#[test]
fn a_failed_start_says_why_and_the_next_one_listens_once() {
    let mut f = Fixture::new(&[]);
    f.backend.connect.once(Err(failure(ErrorKind::Config)));
    assert_eq!(f.start().unwrap_err().kind, ErrorKind::Config);
    assert_eq!(
        (f.link(), f.phase()),
        (ConnectionStatus::Error, Phase::Failed)
    );
    assert_eq!(f.error(), Some(ErrorKind::Config));
    // Nobody listens to it now.
    f.backend.set_status(ConnectionStatus::Online);
    assert_eq!(f.link(), ConnectionStatus::Error);
    f.start().unwrap();
    f.start().unwrap();
    assert_eq!(f.error(), None);
    f.deliver(message("ana", NOW + 1));
    assert_eq!((f.unread(), f.told.borrow().len()), (1, 1));
}

#[test]
fn a_first_sync_that_fails_is_a_failed_start_that_holds_nothing_back() {
    let mut f = Fixture::new(&[Feature::CatchingUpSignal, Feature::OrderedCatchingUp]);
    let listed = f.backend.contacts.held();
    let starting = f.sync.start();
    f.time.settle();
    assert!(f.catching_up());
    listed.send(Err(failure(ErrorKind::Config))).unwrap();
    f.time.block_on(starting).unwrap_err();
    assert_eq!(f.phase(), Phase::Failed);
    assert!(!f.catching_up());
    f.advance(SIGNALLED_CEILING + ms(1_000));
    assert!(!f.catching_up());
}

#[test]
fn an_account_not_linked_yet_leads_to_the_link_screen() {
    let mut f = Fixture::new(&[]);
    f.backend.connect.once(Err(failure(ErrorKind::NoAccount)));
    f.start().unwrap_err();
    assert_eq!(f.phase(), Phase::NeedsLink);
    assert_eq!(f.error(), Some(ErrorKind::NoAccount));
}

#[test]
fn it_can_stop_and_start_again() {
    let mut f = Fixture::ready(&[]);
    f.stop();
    assert_eq!(
        (f.link(), f.phase()),
        (ConnectionStatus::Offline, Phase::Idle)
    );
    f.deliver(message("ana", NOW + 1));
    assert_eq!(f.unread(), 0);
    f.start().unwrap();
    f.deliver(message("ana", NOW + 2));
    assert_eq!((f.unread(), f.told.borrow().len()), (1, 1));
}

#[test]
fn a_stop_first_applies_what_has_arrived() {
    let mut f = Fixture::ready(&[]);
    let theirs = message("ana", NOW + 1);
    for n in 2..100 {
        f.backend.events.emit(&arrival(message("ana", NOW + n)));
    }
    f.backend.events.emit(&arrival(theirs.clone()));
    f.stop();
    assert!(f.stored(&theirs.id).is_some());
}

#[test]
fn a_stop_ends_a_start_that_is_still_on_and_nothing_of_it_goes_on() {
    let mut f = Fixture::new(&[]);
    let connected = f.backend.connect.held();
    let starting = f.sync.start();
    f.time.settle();
    f.stop();
    assert_eq!(
        f.time.block_on(starting).unwrap_err().kind,
        ErrorKind::Aborted
    );
    drop(connected.send(Ok(())));
    f.time.settle();
    assert_eq!(f.phase(), Phase::Idle);
    assert!(!f.catching_up());
    f.start().unwrap();
    assert_eq!(f.phase(), Phase::Ready);
}

#[test]
fn a_start_on_a_healthy_connection_does_nothing() {
    let mut f = Fixture::ready(&[]);
    f.start().unwrap();
    assert_eq!(f.connects(), 0);
}

#[test]
fn a_start_after_the_connection_dropped_connects_again_and_still_listens_once() {
    for status in [ConnectionStatus::Error, ConnectionStatus::Offline] {
        let mut f = Fixture::ready(&[]);
        f.app.stores.session.update(|s| s.set_link(status));
        f.start().unwrap();
        assert_eq!(f.connects(), 1);
        assert_eq!(
            (f.link(), f.phase()),
            (ConnectionStatus::Online, Phase::Ready)
        );
        f.deliver(message("ana", NOW + 1));
        assert_eq!((f.unread(), f.told.borrow().len()), (1, 1));
    }
}

#[test]
fn a_failed_reconnect_keeps_the_chats_and_the_next_start_tries_again() {
    let mut f = Fixture::ready(&[]);
    f.app
        .stores
        .session
        .update(|s| s.set_link(ConnectionStatus::Error));
    f.backend.connect.once(Err(failure(ErrorKind::Config)));
    f.start().unwrap_err();
    assert_eq!(
        (f.link(), f.phase()),
        (ConnectionStatus::Error, Phase::Degraded)
    );
    assert_eq!(f.error(), Some(ErrorKind::Config));
    assert!(!f.catching_up());
    f.start().unwrap();
    assert_eq!((f.link(), f.error()), (ConnectionStatus::Online, None));
    assert_eq!(f.connects(), 2);
}

#[test]
fn a_start_during_another_waits_for_that_one() {
    let mut f = Fixture::new(&[]);
    let connected = f.backend.connect.held();
    let first = f.sync.start();
    let mut second = Box::pin(f.sync.start());
    f.time.settle();
    assert!(second.as_mut().now_or_never().is_none());
    connected.send(Ok(())).unwrap();
    f.time.block_on(first).unwrap();
    f.time.block_on(second).unwrap();
    assert_eq!(f.connects(), 1);
}

#[test]
fn it_tries_again_by_itself_after_longer_and_longer_waits() {
    let mut f = Fixture::new(&[]);
    f.backend
        .connect
        .always(Err(failure(ErrorKind::Unreachable)));
    f.start().unwrap_err();
    assert!(f.retrying());
    assert_eq!(f.connects(), 1);
    for wait in [2_000, 4_000, 8_000, 16_000, 32_000, 60_000, 60_000] {
        f.advance(ms(wait - 1));
        assert_eq!(f.connects(), 0, "before {wait}");
        f.advance(ms(1));
        assert_eq!(f.connects(), 1, "after {wait}");
    }
}

#[test]
fn each_wait_is_up_to_a_tenth_shorter() {
    let mut f = Fixture::random(&[], 1.0);
    f.backend.connect.always(Err(failure(ErrorKind::Timeout)));
    f.start().unwrap_err();
    f.advance(ms(1_799));
    assert_eq!(f.connects(), 1);
    f.advance(ms(1));
    assert_eq!(f.connects(), 1);
}

#[test]
fn once_connected_the_waits_start_over() {
    let mut f = Fixture::new(&[]);
    for _ in 0..3 {
        f.backend.connect.once(Err(failure(ErrorKind::Unreachable)));
    }
    f.start().unwrap_err();
    f.advance(ms(2_000 + 4_000 + 8_000));
    assert_eq!(
        (f.link(), f.phase()),
        (ConnectionStatus::Online, Phase::Ready)
    );
    assert!(!f.retrying());
    f.advance(ms(120_000));
    assert_eq!(f.connects(), 4);
    f.backend.set_status(ConnectionStatus::Error);
    f.advance(ms(1_999));
    assert_eq!(f.connects(), 0);
    f.advance(ms(1));
    assert_eq!(f.connects(), 1);
    assert_eq!(f.link(), ConnectionStatus::Online);
}

#[test]
fn a_start_by_hand_tries_at_once_and_starts_the_waits_over() {
    let mut f = Fixture::new(&[]);
    f.backend
        .connect
        .always(Err(failure(ErrorKind::Unreachable)));
    f.start().unwrap_err();
    f.advance(ms(2_000 + 4_000));
    f.connects();
    f.start().unwrap_err();
    assert_eq!(f.connects(), 1);
    f.advance(ms(1_999));
    assert_eq!(f.connects(), 0);
    f.advance(ms(1));
    assert_eq!(f.connects(), 1);
}

#[test]
fn a_stop_ends_the_tries() {
    for kind in [ErrorKind::Unreachable, ErrorKind::AccountUnavailable] {
        let mut f = Fixture::new(&[]);
        f.backend.connect.always(Err(failure(kind)));
        f.start().unwrap_err();
        f.stop();
        assert!(!f.retrying());
        f.advance(ms(300_000));
        assert_eq!(f.connects(), 1);
    }
}

#[test]
fn what_needs_the_user_is_not_tried_again() {
    for kind in [
        ErrorKind::NoAccount,
        ErrorKind::AccountRequired,
        ErrorKind::NotInstalled,
        ErrorKind::StorageLocked,
        ErrorKind::KeyringLocked,
        ErrorKind::AuthFailed,
        ErrorKind::Config,
        ErrorKind::InvalidResponse,
    ] {
        let mut f = Fixture::new(&[]);
        f.backend.connect.always(Err(failure(kind)));
        f.start().unwrap_err();
        assert!(!f.retrying(), "{kind:?}");
        f.advance(ms(300_000));
        assert_eq!(f.connects(), 1, "{kind:?}");
    }
}

#[test]
fn an_account_that_cannot_be_loaded_is_tried_again_every_minute() {
    let mut f = Fixture::new(&[]);
    f.backend
        .connect
        .once(Err(failure(ErrorKind::AccountUnavailable)));
    f.start().unwrap_err();
    assert_eq!(f.phase(), Phase::Failed);
    assert!(!f.retrying());
    f.advance(ms(59_999));
    assert_eq!(f.connects(), 1);
    f.advance(ms(1));
    assert_eq!(f.connects(), 1);
    assert_eq!(f.phase(), Phase::Ready);
}

#[test]
fn a_stream_that_gives_up_says_so_and_is_tried_again() {
    let mut f = Fixture::ready(&[]);
    f.backend.set_status(ConnectionStatus::Error);
    assert_eq!(
        (f.link(), f.phase()),
        (ConnectionStatus::Error, Phase::Degraded)
    );
    assert_eq!(f.error(), Some(ErrorKind::ConnectionLost));
    assert!(f.retrying());
    f.advance(ms(2_000));
    assert_eq!(f.connects(), 1);
    assert_eq!((f.link(), f.error()), (ConnectionStatus::Online, None));
}

#[test]
fn a_stream_that_gives_up_does_not_replace_the_error_already_known() {
    let mut f = Fixture::ready(&[]);
    f.backend.set_status(ConnectionStatus::Error);
    f.backend.connect.always(Err(failure(ErrorKind::NoAccount)));
    f.start().unwrap_err();
    f.backend.set_status(ConnectionStatus::Error);
    let known = f.app.stores.session.get().error().cloned();
    assert_eq!(known, Some(failure(ErrorKind::NoAccount)));
    assert!(!f.retrying());
}

#[test]
fn an_account_refused_while_connected_disconnects_and_keeps_what_is_shown() {
    let mut f = Fixture::ready(&[]);
    f.emit(&Event::AccountRefused);
    assert_eq!(f.error(), Some(ErrorKind::AccountRefused));
    assert!(f.backend.take_asked().contains(&"disconnect".to_owned()));
    assert!(f.lists(&chat()));
    f.advance(ms(300_000));
    assert_eq!(f.connects(), 0);
}

#[test]
fn an_account_refused_at_the_start_shows_the_saved_chats() {
    let mut f = Fixture::ready(&[]);
    f.deliver(message("ana", NOW + 1));
    f.snapshot.save();
    f.stop();
    f.app.stores.session.update(|s| s.me = None);
    f.app
        .stores
        .conversations
        .update(|c| c.remove_many(&[chat()]));
    f.backend
        .connect
        .once(Err(failure(ErrorKind::AccountRefused)));
    f.start().unwrap_err();
    assert!(f.lists(&chat()));
    assert_eq!(f.phase(), Phase::Degraded);
    assert_eq!(f.unread(), 1);
    let last = f
        .app
        .stores
        .conversations
        .get()
        .last_message(&chat())
        .cloned();
    assert_eq!(last.unwrap().sent_at, NOW + 1);
}

// The steps after connecting

#[test]
fn a_start_is_done_before_the_steps_after_it_and_a_stop_does_not_wait_for_ones_that_hang() {
    let mut f = Fixture::new(&[]);
    f.steps.add(Stage::AfterReady, "hangs", || {
        Box::pin(std::future::pending())
    });
    f.start().unwrap();
    assert!(f.sync.settled().now_or_never().is_none());
    f.stop();
    assert_eq!(f.phase(), Phase::Idle);
}

#[test]
fn the_steps_run_again_after_a_stop_and_the_early_ones_before_anything_is_let_through() {
    let mut f = Fixture::new(&[]);
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    for (stage, name) in [(Stage::BeforeLive, "early"), (Stage::AfterReady, "late")] {
        let (log, session) = (Rc::clone(&log), f.app.stores.session.clone());
        f.steps.add(stage, name, move || {
            let phase = session.get().phase();
            log.borrow_mut().push(format!("{name} {phase:?}"));
            Box::pin(std::future::ready(Ok(())))
        });
    }
    f.start().unwrap();
    f.stop();
    f.start().unwrap();
    let once = ["early Connecting", "late Ready"];
    assert_eq!(*log.borrow(), [once, once].concat());
}

// Catching up

const SIGNALS: &[Feature] = &[Feature::CatchingUpSignal];
const ORDERED: &[Feature] = &[Feature::CatchingUpSignal, Feature::OrderedCatchingUp];

impl Fixture {
    /// A message a second, so that it never falls quiet.
    fn drain_for(&mut self, by: Duration) {
        for _ in 0..by.as_secs() {
            self.advance(ms(1_000));
            let next = NOW + 1 + Millis::try_from(self.told.borrow().len()).unwrap();
            self.deliver(message("ana", next));
        }
    }

    fn drop_and_return(&mut self) {
        self.backend.set_status(ConnectionStatus::Offline);
        self.backend.set_status(ConnectionStatus::Online);
        self.time.settle();
    }

    fn held(&self) -> Vec<bool> {
        self.told.borrow().iter().map(|t| t.2).collect()
    }
}

#[test]
fn a_first_connect_learns_only_then_that_the_backend_says_when_it_is_done() {
    let mut f = Fixture::new(&[]);
    let connected = f.backend.connect.held();
    let starting = f.sync.start();
    f.time.settle();
    assert!(f.catching_up());
    f.backend.features.set(ORDERED.iter().copied().collect());
    connected.send(Ok(())).unwrap();
    f.time.block_on(starting).unwrap();
    f.advance(CEILING + QUIET);
    assert!(f.catching_up());
    f.emit(&Event::CaughtUp(None));
    assert!(!f.catching_up());
}

#[test]
fn a_backlog_already_drained_during_the_first_sync_ends_the_catch_up() {
    let mut f = Fixture::new(ORDERED);
    let listed = f.backend.contacts.held();
    let starting = f.sync.start();
    f.time.settle();
    f.emit(&Event::CatchingUp(Some(1)));
    f.deliver(message("ana", NOW + 1));
    f.emit(&Event::CaughtUp(Some(1)));
    assert!(f.catching_up());
    listed.send(Ok(Vec::new())).unwrap();
    f.time.block_on(starting).unwrap();
    f.time.settle();
    assert_eq!(f.held(), [true]);
    assert!(!f.catching_up());
}

#[test]
fn a_catch_up_ends_behind_the_messages_before_its_end() {
    let mut f = Fixture::ready(SIGNALS);
    for event in [
        Event::CatchingUp(None),
        arrival(message("ana", NOW + 1)),
        Event::CaughtUp(None),
        arrival(message("ana", NOW + 2)),
    ] {
        f.backend.events.emit(&event);
    }
    assert!(f.catching_up());
    f.time.settle();
    assert_eq!(f.held(), [true, false]);
}

#[test]
fn an_end_that_overtakes_its_start_leaves_it_to_the_quiet() {
    let mut f = Fixture::ready(SIGNALS);
    f.emit(&Event::CaughtUp(None));
    f.emit(&Event::CatchingUp(None));
    f.advance(QUIET - ms(1));
    assert!(f.catching_up());
    f.advance(ms(1));
    assert!(!f.catching_up());
}

#[test]
fn a_backend_that_says_when_it_is_done_gets_much_longer() {
    let mut f = Fixture::ready(SIGNALS);
    f.drop_and_return();
    f.drain_for(CEILING + ms(1_000));
    assert!(f.catching_up());
    f.drain_for(SIGNALLED_CEILING - CEILING - ms(2_000));
    assert!(f.catching_up());
    f.drain_for(ms(3_000));
    assert!(!f.catching_up());
}

#[test]
fn one_that_does_not_ends_at_the_short_ceiling() {
    let mut f = Fixture::ready(&[]);
    f.drop_and_return();
    f.drain_for(CEILING - ms(1_000));
    assert!(f.catching_up());
    f.drain_for(ms(2_000));
    assert!(!f.catching_up());
}

#[test]
fn a_stream_that_only_waited_to_reconnect_holds_until_it_is_quiet() {
    let mut f = Fixture::ready(&[]);
    f.backend.set_status(ConnectionStatus::Connecting);
    assert!(!f.catching_up());
    f.backend.set_status(ConnectionStatus::Online);
    assert!(f.catching_up());
    f.advance(QUIET);
    assert!(!f.catching_up());
    // Told online again while it is, there is nothing to catch up on.
    f.backend.set_status(ConnectionStatus::Online);
    assert!(!f.catching_up());
}

#[test]
fn events_still_on_their_way_are_not_quiet() {
    let mut f = Fixture::ready(&[]);
    f.drop_and_return();
    f.backend.busy.set(true);
    f.advance(QUIET * 3);
    assert!(f.catching_up());
    f.backend.busy.set(false);
    f.advance(QUIET);
    assert!(!f.catching_up());
}

#[test]
fn an_ordered_catch_up_ends_only_when_told_or_at_the_ceiling() {
    let mut f = Fixture::ready(ORDERED);
    f.emit(&Event::CatchingUp(None));
    f.advance(QUIET * 4);
    f.deliver(message("ana", NOW + 1));
    f.advance(QUIET * 4);
    assert!(f.catching_up());
    f.emit(&Event::CaughtUp(None));
    assert!(!f.catching_up());

    f.emit(&Event::CatchingUp(None));
    f.advance(SIGNALLED_CEILING - ms(1_000));
    // A sleep later the backend starts over, with all the time there is.
    f.emit(&Event::CatchingUp(None));
    f.advance(SIGNALLED_CEILING - ms(1));
    assert!(f.catching_up());
    f.advance(ms(1));
    assert!(!f.catching_up());
}

#[test]
fn the_end_of_an_earlier_catch_up_does_not_end_the_next() {
    let mut f = Fixture::ready(ORDERED);
    for event in [
        Event::CatchingUp(None),
        arrival(message("ana", NOW + 1)),
        Event::CaughtUp(None),
        Event::CatchingUp(None),
    ] {
        f.backend.events.emit(&event);
    }
    f.time.settle();
    assert!(f.catching_up());
    f.emit(&Event::CaughtUp(None));
    assert!(!f.catching_up());
    // The same, going by the backend's own numbers.
    f.emit(&Event::CatchingUp(Some(2)));
    f.emit(&Event::CaughtUp(Some(1)));
    assert!(f.catching_up());
    f.emit(&Event::CaughtUp(Some(2)));
    assert!(!f.catching_up());
}

#[test]
fn a_dropped_stream_ends_by_the_quiet_and_does_not_loosen_an_ordered_catch_up() {
    let mut f = Fixture::ready(ORDERED);
    f.drop_and_return();
    assert!(f.catching_up());
    f.advance(QUIET);
    assert!(!f.catching_up());

    f.emit(&Event::CatchingUp(None));
    f.drop_and_return();
    f.advance(QUIET * 4);
    assert!(f.catching_up());
    f.emit(&Event::CaughtUp(None));
    assert!(!f.catching_up());
}

// What does not wait its turn

#[test]
fn typing_ends_by_itself() {
    let mut f = Fixture::ready(&[]);
    f.emit(&Event::Typing {
        chat: chat(),
        who: "ana".into(),
        typing: true,
    });
    let typing = |f: &Fixture| f.app.stores.typing.get().who(&chat()).len();
    assert_eq!(typing(&f), 1);
    f.advance(ms(60_000));
    assert_eq!(typing(&f), 0);
}

#[test]
fn a_changed_contact_shows_at_once_and_leaves_a_line_in_their_chat() {
    let mut f = Fixture::ready(&[]);
    let direct = ConversationId::direct(&"ana".into());
    let ana = Conversation {
        member_ids: vec!["me".into(), "ana".into()],
        ..common::direct("ana")
    };
    f.app.stores.conversations.update(|c| c.upsert(ana));
    let known = Contact {
        profile_name: Some("Ana".into()),
        ..contact("ana")
    };
    f.app.stores.contacts.update(|c| c.upsert(known.clone()));
    let renamed = Contact {
        name: "Annie".into(),
        profile_name: Some("Annie".into()),
        ..known
    };
    f.emit(&Event::ContactUpdated(Box::new(renamed)));
    let contacts = f.app.stores.contacts.get();
    assert_eq!(contacts.get(&"ana".into()).unwrap().name, "Annie");
    let count = f.app.archive.run(move |h| h.count(&direct));
    assert_eq!(f.time.block_on(count).unwrap(), 1);
    // The line is no news.
    assert!(f.told.borrow().iter().all(|t| !t.1));
}

#[test]
fn our_profile_keeps_the_photo_of_this_session_while_it_is_the_same_photo() {
    let mut f = Fixture::ready(&[]);
    let mine = |name: &str, version| Contact {
        name: name.into(),
        has_avatar: true,
        avatar_version: Some(version),
        ..contact("me")
    };
    let with_photo = Contact {
        avatar_url: Some("blob:photo".into()),
        ..mine("Me", 1)
    };
    f.app.stores.session.update(|s| s.me = Some(with_photo));
    let me = |f: &Fixture| f.app.stores.session.get().me.clone().unwrap();
    f.emit(&Event::ContactUpdated(Box::new(mine("Mi", 1))));
    assert_eq!(me(&f).name, "Mi");
    assert!(me(&f).is_self);
    assert_eq!(me(&f).avatar_url.as_deref(), Some("blob:photo"));
    f.emit(&Event::ContactUpdated(Box::new(mine("Mi", 2))));
    assert_eq!(me(&f).avatar_url, None);
}

#[test]
fn an_attachment_fetched_from_the_phone_is_noted_at_once() {
    let mut f = Fixture::ready(&[]);
    f.emit(&Event::Backfill {
        target: MessageRef {
            author: "ana".into(),
            sent_at: 5,
        },
        status: BackfillStatus::Ready,
        ids: vec!["a1".into()],
    });
    let session = f.app.stores.session.get();
    let backfill = &session.backfills[&("ana".into(), 5)];
    assert_eq!(backfill.attachment_ids, ["a1"]);
}

#[test]
fn the_phones_privacy_is_read_on_each_connect_and_when_it_changes() {
    let mut f = Fixture::new(&[Feature::PhonePrivacy]);
    f.backend.phone_privacy.always(Ok(PhonePrivacy::default()));
    let asked = |f: &Fixture| {
        let asked = f.backend.take_asked();
        asked.iter().filter(|a| *a == "phone privacy").count()
    };
    f.start().unwrap();
    assert_eq!(asked(&f), 1);
    let known = |f: &Fixture| {
        let session = f.app.stores.session.get();
        !matches!(session.phone_privacy, PhonePrivacyState::Pending)
    };
    assert!(known(&f));
    f.emit(&Event::PhonePrivacyChanged);
    assert_eq!(asked(&f), 1);
    f.drop_and_return();
    assert_eq!(asked(&f), 1);
    // Trying again after an error reads it once, though the stream opens on the way.
    f.app
        .stores
        .session
        .update(|s| s.set_link(ConnectionStatus::Error));
    f.start().unwrap();
    assert_eq!(asked(&f), 1);
}

#[test]
fn a_feature_learned_later_counts_from_then_on() {
    let mut f = Fixture::ready(&[]);
    f.backend
        .features
        .set(Features::default().with(Feature::CatchingUpSignal));
    f.emit(&Event::FeaturesChanged);
    f.drop_and_return();
    f.drain_for(CEILING + ms(1_000));
    assert!(f.catching_up());
}

#[test]
fn reads_that_could_not_be_told_go_out_once_the_stream_is_back() {
    let mut f = Fixture::ready(&[Feature::ReadSync]);
    f.app.stores.local.update(|l| l.mark_accepted(&chat(), NOW));
    f.deliver(message("ana", NOW + 1));
    f.backend
        .mark_read
        .once(Err(failure(ErrorKind::ConnectionLost)));
    let reads = f.sync.reads().clone();
    f.time
        .block_on(async move { reads.mark_read(&chat()).await })
        .unwrap();
    f.time.settle();
    let told = |f: &Fixture| {
        let asked = f.backend.take_asked();
        asked.iter().filter(|a| a.starts_with("read ")).count()
    };
    assert_eq!(told(&f), 1);
    f.drop_and_return();
    assert_eq!(told(&f), 1);
}
