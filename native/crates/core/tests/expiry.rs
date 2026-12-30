//! Disappearing messages go at their time, everywhere, and nothing else does.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use snowdrop_core::backend::{ArchiveState, Feature};
use snowdrop_core::services::expiry::{Expiry, ExpiryHost};
use snowdrop_core::services::{App, Queue};
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_core::{ErrorKind, Result};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_history::Batch;

const NOW: Millis = 1_000_000;

struct Host {
    queue: Queue,
    log: Rc<RefCell<Vec<String>>>,
}

impl ExpiryHost for Host {
    fn queue(&self, purge: LocalBoxFuture<'static, Result<()>>) {
        self.queue.push("purge", purge);
    }

    fn expired(&self, messages: &[MessageId]) {
        self.log
            .borrow_mut()
            .extend(messages.iter().map(|id| format!("expired {id}")));
    }

    fn removed(&self, messages: &[Message]) {
        self.log
            .borrow_mut()
            .extend(messages.iter().map(|m| format!("removed {}", m.id)));
    }
}

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    expiry: Expiry,
    log: Rc<RefCell<Vec<String>>>,
}

fn chat() -> ConversationId {
    ConversationId::group("walks")
}

fn id(sent_at: Millis) -> MessageId {
    MessageId::new(&"ana".into(), sent_at)
}

fn message(sent_at: Millis, expires_at: Option<Millis>) -> Message {
    Message {
        expires_at,
        ..Message::new(chat(), "ana".into(), sent_at)
    }
}

/// From the archive, with a countdown that waits to be seen.
fn imported(sent_at: Millis) -> Message {
    Message {
        history_cursor: Some(format!("archive:{sent_at}")),
        expires_after_read_ms: Some(5_000),
        ..message(sent_at, None)
    }
}

fn state(sent_at: Millis, expires_at: Option<Millis>) -> ArchiveState {
    ArchiveState {
        id: id(sent_at),
        expires_at,
        unavailable: false,
    }
}

impl Fixture {
    fn new() -> Self {
        let time = TestRuntime::starting_at(NOW);
        let backend = FakeBackend::new(contact("me"), [Feature::HistoryArchive]);
        let app = app(&time, &backend);
        app.stores.session.update(|s| s.me = Some(contact("me")));
        let log = Rc::new(RefCell::new(Vec::new()));
        let host = Host {
            queue: Queue::new(&time.runtime),
            log: Rc::clone(&log),
        };
        let expiry = Expiry::new(Rc::clone(&app), host);
        Self {
            time,
            backend,
            app,
            expiry,
            log,
        }
    }

    /// Stores and shows them, each unread.
    fn store(&mut self, messages: Vec<Message>) {
        let store = move |h: &mut snowdrop_history::History| {
            h.upsert_many(messages, Batch::Newer, |_, new| new)
        };
        let messages = self
            .time
            .block_on(self.app.archive.run(store))
            .unwrap()
            .messages;
        let stores = &self.app.stores;
        stores
            .messages
            .update(|m| m.replace_window(&chat(), messages.clone(), false, false));
        for message in messages {
            stores.conversations.update(|c| {
                c.apply_incoming(&message, &"me".into());
                c.note_latest(Rc::new(message));
            });
        }
    }

    fn advance(&mut self, ms: u64) {
        self.time.advance(Duration::from_millis(ms));
    }

    fn run<F: Future<Output = Result<()>> + 'static>(
        &mut self,
        work: impl FnOnce(Expiry) -> F,
    ) -> Result<()> {
        let work = work(self.expiry.clone());
        self.time.block_on(work)
    }

    fn left(&mut self) -> Vec<Message> {
        let list = self
            .app
            .archive
            .run(|h| h.list_after(&chat(), snowdrop_domain::Seq::from(0)));
        self.time.block_on(list).unwrap()
    }

    fn left_ids(&mut self) -> Vec<MessageId> {
        self.left().into_iter().map(|m| m.id).collect()
    }
}

#[test]
fn a_message_goes_at_its_time_and_from_everywhere() {
    let mut f = Fixture::new();
    f.store(vec![
        message(1, None),
        message(2, Some(NOW + 40_000)),
        message(3, Some(NOW + 70_000)),
    ]);
    f.expiry.start();
    f.advance(39_999);
    assert!(f.log.take().is_empty());
    f.advance(1);
    assert_eq!(f.log.take(), ["expired ana:2", "removed ana:2"]);
    assert!(f.expiry.was_purged(&id(2)));
    f.advance(29_999);
    assert!(f.log.take().is_empty());
    f.advance(1);
    assert_eq!(f.log.take(), ["expired ana:3", "removed ana:3"]);
    assert_eq!(f.left_ids(), [id(1)]);
    let stores = &f.app.stores;
    let shown: Vec<_> = stores
        .messages
        .get()
        .window(&chat())
        .unwrap()
        .messages()
        .iter()
        .map(|m| m.id.clone())
        .collect();
    assert_eq!(shown, [id(1)]);
    assert_eq!(stores.conversations.get().unread(&chat()).count, 1);
    assert_eq!(
        stores.conversations.get().last_message(&chat()).unwrap().id,
        id(1)
    );
}

#[test]
fn a_countdown_that_begins_later_is_met_too() {
    let mut f = Fixture::new();
    f.expiry.start();
    f.advance(1_000);
    f.store(vec![message(1, Some(NOW + 5_000))]);
    f.expiry.note_expiry(NOW + 5_000);
    f.expiry.note_expiry(NOW + 9_000);
    f.advance(4_000);
    assert_eq!(f.log.take().len(), 2);
}

#[test]
fn the_longest_time_is_met_too() {
    const FOUR_WEEKS: u64 = 28 * 24 * 60 * 60 * 1_000;
    let mut f = Fixture::new();
    let at = NOW + i64::try_from(FOUR_WEEKS).unwrap();
    f.store(vec![message(1, Some(at))]);
    f.expiry.start();
    f.advance(FOUR_WEEKS - 1);
    assert!(f.log.take().is_empty());
    f.advance(1);
    assert_eq!(f.log.take().len(), 2);
    assert!(f.left().is_empty());
}

#[test]
fn nothing_goes_before_the_start_or_after_the_stop() {
    let mut f = Fixture::new();
    f.store(vec![message(1, Some(NOW + 1_000))]);
    f.expiry.note_expiry(NOW + 1_000);
    f.advance(60_000);
    f.expiry.start();
    f.expiry.stop();
    f.advance(60_000);
    assert_eq!(f.left_ids(), [id(1)]);
    assert!(f.log.take().is_empty());
}

#[test]
fn any_number_goes_at_once() {
    let mut f = Fixture::new();
    f.store((0..1_200).map(|at| message(at, Some(NOW - 1))).collect());
    f.run(|e| async move { e.purge().await }).unwrap();
    assert!(f.left().is_empty());
}

#[test]
fn the_oldest_purged_ids_are_forgotten_first() {
    let f = Fixture::new();
    (0..2_001).for_each(|at| f.expiry.remember(id(at)));
    assert!(!f.expiry.was_purged(&id(0)));
    assert!(f.expiry.was_purged(&id(1)) && f.expiry.was_purged(&id(2_000)));
}

#[test]
fn seeing_an_imported_message_starts_its_countdown() {
    let mut f = Fixture::new();
    f.store(vec![
        imported(1),
        imported(2),
        imported(3),
        message(4, None),
        imported(5),
    ]);
    f.expiry.start();
    f.advance(0);
    f.backend.archive_state.once(Ok(vec![
        state(1, Some(NOW + 3_000)),
        state(2, Some(NOW - 1)),
        ArchiveState {
            unavailable: true,
            ..state(3, None)
        },
    ]));
    let ids = [1, 2, 3, 4].map(id);
    f.run(move |e| async move { e.seen(&chat(), &ids).await })
        .unwrap();
    assert_eq!(
        f.backend.take_asked(),
        ["start countdowns ana:1,ana:2,ana:3"]
    );
    assert_eq!(f.left_ids(), [id(1), id(4), id(5)]);
    let first = &f.left()[0];
    assert_eq!(
        (first.expires_at, first.expires_after_read_ms),
        (Some(NOW + 3_000), None)
    );
    let shown = f
        .app
        .stores
        .messages
        .get()
        .message(&chat(), &id(1))
        .cloned();
    assert_eq!(shown.unwrap().expires_at, Some(NOW + 3_000));
    // Seen again, or in a chat it is not in: nothing to ask.
    f.run(|e| async move { e.seen(&chat(), &[id(1)]).await })
        .unwrap();
    f.run(|e| async move { e.seen(&ConversationId::group("other"), &[id(5)]).await })
        .unwrap();
    assert!(f.backend.take_asked().is_empty());
    f.advance(3_000);
    assert_eq!(f.left_ids(), [id(4), id(5)]);
}

#[test]
fn a_message_is_asked_about_once_at_a_time_and_again_after_a_failure() {
    let mut f = Fixture::new();
    f.store(vec![imported(1)]);
    let answer = f.backend.archive_state.held();
    let expiry = f.expiry.clone();
    let failed = Rc::new(RefCell::new(None));
    let into = Rc::clone(&failed);
    let work = async move { *into.borrow_mut() = expiry.seen(&chat(), &[id(1)]).await.err() };
    f.time.runtime.spawn(work).detach();
    f.time.settle();
    f.run(|e| async move { e.seen(&chat(), &[id(1), id(1)]).await })
        .unwrap();
    assert_eq!(f.backend.take_asked().len(), 1);
    drop(answer);
    f.time.settle();
    assert_eq!(failed.take().unwrap().kind, ErrorKind::ConnectionLost);
    // An answer that says nothing is a failure as well.
    for answer in [state(1, None), state(1, Some(0))] {
        f.backend.archive_state.once(Ok(vec![answer]));
        let result = f.run(|e| async move { e.seen(&chat(), &[id(1)]).await });
        assert_eq!(result.unwrap_err().kind, ErrorKind::InvalidResponse);
    }
    assert_eq!(f.left()[0].expires_after_read_ms, Some(5_000));
}

#[test]
fn a_countdown_started_before_a_crash_is_taken_over() {
    let mut f = Fixture::new();
    f.backend.archive_id.always(Ok(Some("archive".to_owned())));
    f.store(vec![imported(1), imported(2), imported(3)]);
    f.backend.archive_state.once(Ok(vec![
        state(1, Some(NOW + 3_000)),
        state(2, None),
        state(3, Some(NOW)),
    ]));
    f.run(|e| async move { e.recover_countdowns().await })
        .unwrap();
    assert_eq!(
        f.backend.take_asked(),
        ["archive id", "ask countdowns ana:1,ana:2,ana:3"]
    );
    let left: Vec<_> = f
        .left()
        .into_iter()
        .map(|m| (m.sent_at, m.expires_at))
        .collect();
    assert_eq!(left, [(1, Some(NOW + 3_000)), (2, None)]);
    // Only the one still waiting is asked about now, and an answer about another is no answer.
    f.backend.archive_state.once(Ok(vec![state(1, None)]));
    let result = f.run(|e| async move { e.recover_countdowns().await });
    assert_eq!(result.unwrap_err().kind, ErrorKind::InvalidResponse);
    assert_eq!(
        f.backend.take_asked(),
        ["archive id", "ask countdowns ana:2"]
    );
}

/// Linking again makes another archive, and a program without archives may take over the account.
#[test]
fn what_waited_for_an_archive_that_is_gone_counts_from_now() {
    for archive in [Some("archive-2".to_owned()), None] {
        let mut f = Fixture::new();
        f.backend.archive_id.always(Ok(archive));
        f.store(vec![imported(1), message(4, None)]);
        f.run(|e| async move { e.recover_countdowns().await })
            .unwrap();
        let asked = f.backend.take_asked();
        assert!(asked.iter().all(|a| !a.contains("countdowns")), "{asked:?}");
        let left = f.left();
        assert_eq!(
            (left[0].expires_at, left[0].expires_after_read_ms),
            (Some(NOW + 5_000), None)
        );
        f.expiry.start();
        f.advance(5_000);
        assert_eq!(f.left_ids(), [id(4)]);
    }
}
