//! Bringing the backend's whole archive into the history.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use common::group;
use futures_channel::oneshot;
use serde_json::{Value, json};
use snowdrop_core::archive::Step;
use snowdrop_core::backend::{Feature, HistoryPage};
use snowdrop_core::records::{MemoryRecords, Records};
use snowdrop_core::services::App;
use snowdrop_core::services::deleted_messages::DeletedMessages;
use snowdrop_core::services::early::Early;
use snowdrop_core::services::history::{HistoryService, Limits};
use snowdrop_core::services::history_import::{HistoryImportService, ImportParts, Pace};
use snowdrop_core::services::read_state::ReadState;
use snowdrop_core::stores::session::{HistoryImport, Session};
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact, message};
use snowdrop_core::{Error, ErrorKind};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Attachment, Reaction};
use snowdrop_domain::{ConversationId, Message, MessageId, Seq};
use snowdrop_history::{Batch, From};

const NOW: Millis = 1_790_000_000_000;
const KEY: &str = "snowdrop.historyImport:signal-cli:+15551234567";

fn a() -> ConversationId {
    ConversationId::group("a")
}

fn b() -> ConversationId {
    ConversationId::group("b")
}

fn in_chat(chat: &ConversationId, at: Millis) -> Message {
    Message {
        conversation_id: chat.clone(),
        seq: None,
        body: format!("message {at}"),
        history_cursor: Some(format!("archive-1:{at}")),
        ..message("ana", at)
    }
}

fn run_of(chat: &ConversationId, from: Millis, to: Millis) -> Vec<Message> {
    (from..=to).map(|at| in_chat(chat, at)).collect()
}

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    early: Rc<Early>,
    deleted: DeletedMessages,
    records: Rc<MemoryRecords>,
    history: HistoryService,
    import: HistoryImportService,
}

fn pace() -> Pace {
    Pace {
        page: 2,
        between_pages: Duration::ZERO,
        before_retry: Duration::ZERO,
    }
}

impl Fixture {
    /// Ready, with an archive and chats `a` and `b` listed.
    fn new() -> Self {
        let mut f = Self::with(&[Feature::History, Feature::HistoryArchive]);
        f.ready();
        f
    }

    fn with(features: &[Feature]) -> Self {
        Self::paced(features, pace())
    }

    fn paced(features: &[Feature], pace: Pace) -> Self {
        let time = TestRuntime::starting_at(NOW);
        let backend = FakeBackend::new(contact("me"), features.iter().copied());
        backend.archive_id.always(Ok(Some("archive-1".to_owned())));
        let app = app(&time, &backend);
        app.stores
            .conversations
            .update(|c| c.upsert_many([group("a"), group("b")]));
        app.stores.session.update(|s| s.me = Some(contact("me")));
        let early = Rc::new(Early::default());
        let records = Rc::new(MemoryRecords::default());
        let deleted = DeletedMessages::new(
            Rc::clone(&records) as _,
            || "demo".to_owned(),
            time.runtime.clone(),
        );
        let history = HistoryService::new(
            Rc::clone(&app),
            Rc::clone(&early),
            deleted.clone(),
            || {},
            Limits::default(),
        );
        let parts = ImportParts {
            early: Rc::clone(&early),
            deleted: deleted.clone(),
            records: Rc::clone(&records) as _,
            scope: Box::new(|| "signal-cli:+15551234567".to_owned()),
            reads: ReadState::new(Rc::clone(&app), |_| {}),
            history: history.clone(),
        };
        let import = HistoryImportService::new(Rc::clone(&app), parts, pace);
        Self {
            time,
            backend,
            app,
            early,
            deleted,
            records,
            history,
            import,
        }
    }

    fn ready(&mut self) {
        self.app.stores.session.update(Session::mark_synced);
    }

    fn serve(&self, chat: &ConversationId, messages: Vec<Message>) {
        self.backend
            .archived
            .borrow_mut()
            .insert(chat.clone(), messages);
    }

    /// Four messages in each chat.
    fn serve_both(&self) {
        self.serve(&a(), run_of(&a(), 1, 4));
        self.serve(&b(), run_of(&b(), 101, 104));
    }

    fn run(&mut self) {
        let work = self.import.start();
        self.time.block_on(work);
    }

    fn begin(&mut self) -> Rc<Cell<bool>> {
        let work = self.import.start();
        self.spawn(work)
    }

    fn spawn(&mut self, work: impl Future<Output = ()> + 'static) -> Rc<Cell<bool>> {
        let done = Rc::new(Cell::new(false));
        let ended = Rc::clone(&done);
        self.time
            .runtime
            .spawn(async move {
                work.await;
                ended.set(true);
            })
            .detach();
        self.time.settle();
        done
    }

    fn hold_page(&self) -> oneshot::Sender<()> {
        let (release, gate) = oneshot::channel();
        self.backend.page_gates.borrow_mut().push_back(gate);
        release
    }

    fn release(&mut self, gate: oneshot::Sender<()>) {
        let _ = gate.send(());
        self.time.settle();
    }

    fn store(&mut self, messages: Vec<Message>) {
        let write = self
            .app
            .archive
            .run(move |h| h.upsert_many(messages, Batch::Newer, |held, _| held));
        self.time.block_on(write).unwrap();
    }

    fn stored(&mut self, chat: &ConversationId) -> Vec<Message> {
        let chat = chat.clone();
        let read = self
            .app
            .archive
            .run(move |h| h.page(&chat, From::Oldest, 1000));
        self.time.block_on(read).unwrap()
    }

    fn times(&mut self, chat: &ConversationId) -> Vec<Millis> {
        self.stored(chat).iter().map(|m| m.sent_at).collect()
    }

    fn progress(&self) -> HistoryImport {
        self.app.stores.session.get().history_import.clone()
    }

    fn record(&self) -> Option<Value> {
        let text = self.records.get(KEY)?;
        let envelope: Value = serde_json::from_str(&text).unwrap();
        Some(envelope["data"].clone())
    }

    fn write_record(&self, data: &Value) {
        let text = json!({ "v": 1, "data": data }).to_string();
        self.records.set(KEY, &text).unwrap();
    }

    /// Which chats were asked for, one entry per page.
    fn asked(&self) -> Vec<ConversationId> {
        let queries = self.backend.history_queries.borrow();
        queries.iter().map(|(chat, _)| chat.clone()).collect()
    }

    fn forget(&self) {
        self.backend.history_queries.borrow_mut().clear();
    }
}

fn done(imported: u64) -> HistoryImport {
    HistoryImport::Done { imported }
}

fn refused() -> Error {
    Error::new(ErrorKind::Io, "refused")
}

fn failed_text(progress: &HistoryImport) -> &str {
    match progress {
        HistoryImport::Failed { error, .. } => &error.detail,
        other => panic!("not failed: {other:?}"),
    }
}

#[test]
fn pages_every_chat_back_to_its_start() {
    let mut f = Fixture::new();
    f.serve_both();
    f.run();
    assert_eq!(f.progress(), done(8));
    assert_eq!(f.times(&a()), [1, 2, 3, 4]);
    assert_eq!(f.times(&b()), [101, 102, 103, 104]);
    assert_eq!(f.asked(), [a(), a(), b(), b()]);
    let cursors: Vec<Option<String>> = f
        .backend
        .history_queries
        .borrow()
        .iter()
        .map(|(_, q)| q.before.clone().and_then(|b| b.cursor))
        .collect();
    assert_eq!(
        cursors,
        [
            None,
            Some("archive-1:3".to_owned()),
            None,
            Some("archive-1:103".to_owned())
        ]
    );
    assert_eq!(
        f.record().unwrap(),
        json!({
            "archiveId": "archive-1",
            "status": "done",
            "conversations": {
                "group:a": { "done": true, "cursor": "archive-1:1" },
                "group:b": { "done": true, "cursor": "archive-1:101" },
            },
            "imported": 8,
            "startedAt": NOW,
            "finishedAt": NOW,
        })
    );
}

#[test]
fn says_how_far_it_is_in_whole_chats() {
    let mut f = Fixture::new();
    f.serve_both();
    let gates = [f.hold_page(), f.hold_page(), f.hold_page()];
    f.begin();
    let importing = |percent, imported| HistoryImport::Importing { percent, imported };
    assert_eq!(f.progress(), importing(0, 0));
    let [first, second, third] = gates;
    f.release(first);
    f.time.advance(Duration::ZERO);
    assert_eq!(f.progress(), importing(0, 2));
    f.release(second);
    f.time.advance(Duration::ZERO);
    assert_eq!(f.progress(), importing(50, 4));
    f.release(third);
}

/// 100 ms between pages and a second before a retry.
fn slow() -> Fixture {
    let pace = Pace {
        page: 2,
        between_pages: Duration::from_millis(100),
        before_retry: Duration::from_secs(1),
    };
    let mut f = Fixture::paced(&[Feature::History, Feature::HistoryArchive], pace);
    f.ready();
    f
}

#[test]
fn takes_its_time_and_records_every_step() {
    let mut f = slow();
    let conversations = &f.app.stores.conversations;
    conversations.update(|c| c.upsert(group("c")));
    f.begin();
    let importing = |percent| HistoryImport::Importing {
        percent,
        imported: 0,
    };
    // The last chat is done, and the import is not yet.
    for (percent, chats) in [(33, 1), (67, 2), (99, 3)] {
        assert_eq!(f.progress(), importing(percent));
        let record = f.record().unwrap();
        assert_eq!(record["conversations"].as_object().unwrap().len(), chats);
        f.time.advance(Duration::from_millis(99));
        assert_eq!(f.progress(), importing(percent));
        f.time.advance(Duration::from_millis(1));
    }
    assert_eq!(f.progress(), done(0));
}

#[test]
fn a_page_that_worked_starts_the_tries_over() {
    let mut f = slow();
    f.app.stores.conversations.update(|c| c.remove_many(&[b()]));
    let page = |at, more| {
        Ok(HistoryPage {
            messages: vec![in_chat(&a(), at)],
            has_more_before: more,
            read_up_to: None,
        })
    };
    for answer in [
        Err(refused()),
        page(2, true),
        Err(refused()),
        Err(refused()),
        page(1, false),
    ] {
        f.backend.history.once(answer);
    }
    f.begin();
    f.time.advance(Duration::from_millis(999));
    assert_eq!(f.asked().len(), 1);
    f.time.advance(Duration::from_millis(1));
    assert_eq!(f.asked().len(), 2);
    f.time.advance(Duration::from_secs(5));
    assert_eq!(f.progress(), done(2));
}

#[test]
fn applies_what_was_held_for_a_message_not_imported_yet() {
    let mut f = Fixture::new();
    f.serve_both();
    let target = in_chat(&a(), 2).id;
    f.early
        .ops
        .borrow_mut()
        .hold(target.clone(), Arc::new(|m| m.deleted = true), NOW);
    f.run();
    let stored = f.stored(&a());
    assert!(stored.iter().find(|m| m.id == target).unwrap().deleted);
}

#[test]
fn what_was_held_is_kept_when_a_page_cannot_be_stored() {
    let mut f = Fixture::new();
    f.serve(&a(), run_of(&a(), 1, 2));
    let target = in_chat(&a(), 2).id;
    let delete = Arc::new(|m: &mut Message| m.deleted = true);
    f.early.ops.borrow_mut().hold(target.clone(), delete, NOW);
    // What the chat holds is counted, then the page is written, and tried again.
    f.app.archive.script([Step::Pass, Step::Fail]);
    f.run();
    let stored = f.stored(&a());
    assert_eq!(stored.len(), 2);
    assert!(stored.iter().find(|m| m.id == target).unwrap().deleted);
}

#[test]
fn stop_ends_a_run_still_waiting_for_the_session() {
    let mut f = Fixture::with(&[Feature::History, Feature::HistoryArchive]);
    f.serve_both();
    let running = f.begin();
    assert!(!running.get());
    let stop = f.import.stop();
    f.time.block_on(stop);
    assert!(running.get());
    f.ready();
    f.time.settle();
    assert!(f.asked().is_empty());
    assert_eq!(f.progress(), HistoryImport::Idle);
}

#[test]
fn waits_until_the_session_is_ready() {
    let mut f = Fixture::with(&[Feature::History, Feature::HistoryArchive]);
    f.serve_both();
    let running = f.begin();
    assert!(f.asked().is_empty());
    f.ready();
    f.time.settle();
    f.time.advance(Duration::from_secs(1));
    assert!(running.get());
    assert_eq!(f.progress(), done(8));
}

#[test]
fn pauses_while_catching_up() {
    let mut f = Fixture::new();
    f.serve_both();
    let gate = f.hold_page();
    let running = f.begin();
    f.app.stores.session.update(|s| s.set_catching_up(true));
    f.release(gate);
    f.time.advance(Duration::from_secs(60));
    assert_eq!(f.asked().len(), 1);
    assert!(!running.get());
    f.app.stores.session.update(|s| s.set_catching_up(false));
    f.time.advance(Duration::from_secs(1));
    assert_eq!(f.progress(), done(8));
}

#[test]
fn with_no_archive_there_is_nothing_to_do() {
    let mut f = Fixture::new();
    f.backend.archive_id.always(Ok(None));
    f.run();
    assert_eq!(f.progress(), HistoryImport::Idle);
    assert!(f.asked().is_empty());
    assert_eq!(f.record(), None);
}

#[test]
fn never_asks_a_backend_without_an_archive() {
    let mut f = Fixture::with(&[Feature::History]);
    f.ready();
    f.run();
    assert!(f.backend.take_asked().is_empty());
    assert_eq!(f.progress(), HistoryImport::Idle);
}

#[test]
fn a_failed_archive_check_leaves_things_as_they_were() {
    let mut f = Fixture::new();
    f.backend.archive_id.always(Err(refused()));
    f.run();
    assert_eq!(f.progress(), HistoryImport::Idle);
    assert_eq!(f.record(), None);
}

#[test]
fn a_failing_chat_is_skipped_and_only_it_is_asked_for_again() {
    let mut f = Fixture::new();
    f.serve(&b(), run_of(&b(), 101, 104));
    f.backend.history.always(Err(refused()));
    f.run();
    assert_eq!(f.asked(), [a(), a(), a(), b(), b()]);
    assert_eq!(
        failed_text(&f.progress()),
        "1 chat could not be imported: refused"
    );
    assert_eq!(f.record().unwrap()["status"], "failed");
    assert_eq!(f.times(&b()), [101, 102, 103, 104]);

    f.forget();
    f.serve(&a(), run_of(&a(), 1, 4));
    f.run();
    assert_eq!(f.asked(), [a(), a()]);
    assert_eq!(f.progress(), done(8));
    assert_eq!(f.record().unwrap().get("error"), None);
}

#[test]
fn two_failing_chats_are_counted() {
    let mut f = Fixture::new();
    f.backend.history.always(Err(refused()));
    f.run();
    assert_eq!(
        failed_text(&f.progress()),
        "2 chats could not be imported: refused"
    );
    assert_eq!(f.asked().len(), 6);
}

#[test]
fn a_page_that_fails_once_is_tried_again() {
    let mut f = Fixture::new();
    f.serve(&b(), run_of(&b(), 101, 104));
    f.backend.history.once(Err(refused()));
    f.run();
    assert_eq!(f.asked(), [a(), a(), b(), b()]);
    assert_eq!(f.progress(), done(4));
}

#[test]
fn an_archive_that_does_not_move_back_fails_that_chat_without_retrying() {
    let mut f = Fixture::new();
    f.serve(&b(), run_of(&b(), 101, 104));
    f.backend.history.always(Ok(HistoryPage {
        messages: vec![in_chat(&a(), 4)],
        has_more_before: true,
        read_up_to: None,
    }));
    f.run();
    assert_eq!(f.asked(), [a(), a(), b(), b()]);
    assert!(failed_text(&f.progress()).contains("does not move back"));
    assert_eq!(f.times(&b()), [101, 102, 103, 104]);
}

#[test]
fn a_page_with_more_before_it_needs_a_cursor() {
    let mut f = Fixture::new();
    f.backend.history.always(Ok(HistoryPage {
        messages: vec![Message {
            history_cursor: None,
            ..in_chat(&a(), 4)
        }],
        has_more_before: true,
        read_up_to: None,
    }));
    f.run();
    assert!(failed_text(&f.progress()).contains("no cursor"));
}

#[test]
fn resumes_from_the_recorded_cursor() {
    let mut f = Fixture::new();
    f.serve_both();
    f.write_record(&json!({
        "archiveId": "archive-1",
        "status": "importing",
        "conversations": {
            "group:a": { "done": true },
            "group:b": { "done": false, "cursor": "archive-1:103" },
        },
        "imported": 6,
        "startedAt": 5,
    }));
    f.run();
    assert_eq!(f.asked(), [b()]);
    assert_eq!(f.times(&b()), [101, 102]);
    assert_eq!(f.progress(), done(8));
    assert_eq!(f.record().unwrap()["startedAt"], 5);
}

#[test]
fn a_finished_import_asks_for_nothing() {
    let mut f = Fixture::new();
    f.serve_both();
    f.run();
    f.forget();
    // Neither for a chat that appeared since: what it has came with it.
    let conversations = &f.app.stores.conversations;
    conversations.update(|c| c.upsert(group("later")));
    f.run();
    assert!(f.asked().is_empty());
    assert_eq!(f.progress(), done(8));
}

#[test]
fn another_archive_or_a_damaged_record_starts_over() {
    let damaged = json!({ "archiveId": "archive-1", "status": "half" });
    let other = json!({
        "archiveId": "archive-0", "status": "done", "conversations": {},
        "imported": 1, "startedAt": 1,
    });
    for record in [damaged, other] {
        let mut f = Fixture::new();
        f.serve_both();
        f.write_record(&record);
        f.run();
        assert_eq!(f.progress(), done(8));
    }
}

#[test]
fn keeps_stored_rows_and_their_place_and_disappearing_times() {
    let mut f = Fixture::new();
    f.store(vec![in_chat(&a(), 4)]);
    let seq = f.stored(&a())[0].seq;
    let mut archive = run_of(&a(), 1, 4);
    archive[0].expires_at = Some(NOW + 60_000);
    archive[1].expires_after_read_ms = Some(5000);
    f.serve(&a(), archive);
    f.run();
    let stored = f.stored(&a());
    assert_eq!(stored.len(), 4);
    let of = |at| stored.iter().find(|m| m.sent_at == at).unwrap();
    assert_eq!(of(4).seq, seq);
    assert_eq!(of(1).expires_at, Some(NOW + 60_000));
    assert_eq!(of(2).expires_after_read_ms, Some(5000));
}

#[test]
fn a_chat_with_nothing_stored_is_not_touched_on_screen() {
    let mut f = Fixture::new();
    f.serve_both();
    let changes = Rc::new(Cell::new(0));
    let (of_chats, of_messages) = (Rc::clone(&changes), Rc::clone(&changes));
    let _chats = f
        .app
        .stores
        .conversations
        .subscribe(move || of_chats.set(of_chats.get() + 1));
    let _messages = f
        .app
        .stores
        .messages
        .subscribe(move || of_messages.set(of_messages.get() + 1));
    f.run();
    assert_eq!(changes.get(), 0);
}

#[test]
fn reset_forgets_the_record_and_the_next_start_imports_again() {
    let mut f = Fixture::new();
    f.serve_both();
    f.run();
    f.import.reset();
    assert_eq!(f.record(), None);
    assert_eq!(f.progress(), HistoryImport::Idle);
    f.forget();
    f.run();
    assert_eq!(f.asked().len(), 4);
    assert_eq!(f.progress(), done(8));
}

#[test]
fn a_run_reset_while_its_page_was_on_the_way_writes_nothing() {
    let mut f = Fixture::new();
    f.serve_both();
    let gate = f.hold_page();
    let running = f.begin();
    f.import.reset();
    f.release(gate);
    assert!(running.get());
    assert_eq!(f.record(), None);
    assert_eq!(f.times(&a()), Vec::<Millis>::new());
    assert_eq!(f.progress(), HistoryImport::Idle);
}

#[test]
fn a_start_just_after_a_reset_runs_afresh() {
    let mut f = Fixture::new();
    f.serve(&a(), run_of(&a(), 1, 4));
    f.serve(&b(), run_of(&b(), 101, 102));
    let gate = f.hold_page();
    f.begin();
    f.import.reset();
    let again = f.begin();
    f.release(gate);
    f.time.advance(Duration::from_secs(1));
    assert!(again.get());
    assert_eq!(f.progress(), done(6));
    let newest = f
        .backend
        .history_queries
        .borrow()
        .iter()
        .filter(|(chat, q)| *chat == a() && q.before.is_none())
        .count();
    assert_eq!(newest, 2);
}

#[test]
fn starts_asked_for_while_running_are_the_same_run() {
    let mut f = Fixture::new();
    f.serve_both();
    let gate = f.hold_page();
    let (first, second) = (f.begin(), f.begin());
    f.release(gate);
    f.time.advance(Duration::from_secs(1));
    assert!(first.get() && second.get());
    assert_eq!(f.asked().len(), 4);
}

fn delete_request(f: &Fixture, chat: &ConversationId) {
    f.app.stores.local.update(|l| l.mark_deleted(chat, NOW));
}

#[test]
fn never_imports_a_deleted_request_also_once_it_is_listed_again() {
    let mut f = Fixture::new();
    f.serve_both();
    delete_request(&f, &a());
    f.app.stores.conversations.update(|c| c.remove_many(&[a()]));
    f.run();
    assert_eq!(f.asked(), [b(), b()]);
    assert!(f.times(&a()).is_empty());
    assert_eq!(
        f.record().unwrap()["conversations"]["group:a"]["done"],
        true
    );

    // The sender writes again, so it is no longer marked: the record still says done.
    f.app.stores.local.update(|l| l.clear_deleted(&a()));
    f.app.stores.conversations.update(|c| c.upsert(group("a")));
    let mut record = f.record().unwrap();
    record["status"] = json!("importing");
    f.write_record(&record);
    f.forget();
    f.run();
    assert!(f.asked().is_empty());
}

#[test]
fn a_request_deleted_while_its_page_was_on_the_way_is_not_stored() {
    let mut f = Fixture::new();
    f.serve(&a(), run_of(&a(), 1, 4));
    f.app.stores.conversations.update(|c| c.remove_many(&[b()]));
    let gate = f.hold_page();
    f.begin();
    delete_request(&f, &a());
    f.release(gate);
    assert_eq!(f.asked().len(), 1);
    assert!(f.times(&a()).is_empty());
    assert_eq!(f.progress(), done(0));
}

#[test]
fn leaves_deleted_messages_out() {
    let mut f = Fixture::new();
    f.serve_both();
    f.deleted.add_messages(&[in_chat(&a(), 2).id]);
    f.run();
    assert_eq!(f.times(&a()), [1, 3, 4]);
    assert_eq!(f.progress(), done(7));
}

/// As after linking again: stored up to 4, and the new archive has more.
fn relinked(to: Millis) -> Fixture {
    let mut f = Fixture::new();
    f.backend
        .archive_id
        .always(Ok(Some("archive-2".to_owned())));
    f.store(run_of(&a(), 1, 4));
    let archive = run_of(&a(), 1, to)
        .into_iter()
        .map(|m| Message {
            history_cursor: Some(format!("archive-2:{}", m.sent_at)),
            ..m
        })
        .collect();
    f.serve(&a(), archive);
    f
}

#[test]
fn importing_again_merges_and_points_at_the_new_archive() {
    let mut f = Fixture::new();
    let stored = Message {
        reactions: vec![Reaction {
            emoji: "👍".to_owned(),
            author_id: "bo".into(),
            at: 5,
        }],
        pinned: Some(true),
        attachments: vec![file("history:archive-1:1:0")],
        ..in_chat(&a(), 1)
    };
    f.store(vec![stored, in_chat(&a(), 2)]);
    f.backend
        .archive_id
        .always(Ok(Some("archive-2".to_owned())));
    let edited = Message {
        body: "edited".to_owned(),
        edited_at: Some(9),
        attachments: vec![file("history:archive-2:1:0")],
        history_cursor: Some("archive-2:1".to_owned()),
        ..in_chat(&a(), 1)
    };
    let gone = Message {
        deleted: true,
        body: String::new(),
        ..in_chat(&a(), 2)
    };
    f.serve(&a(), vec![edited, gone]);
    f.run();
    let now = f.stored(&a());
    assert_eq!(now.len(), 2);
    assert_eq!(now[0].body, "edited");
    assert_eq!(now[0].reactions.len(), 1);
    assert_eq!(now[0].pinned, Some(true));
    assert_eq!(now[0].history_cursor.as_deref(), Some("archive-2:1"));
    assert_eq!(now[0].attachments[0].id, "history:archive-2:1:0");
    assert!(now[1].deleted);
    assert_eq!(now[1].body, "");
}

fn file(id: &str) -> Attachment {
    Attachment {
        id: id.to_owned(),
        content_type: "image/png".to_owned(),
        ..Attachment::default()
    }
}

#[test]
fn what_arrived_while_unlinked_goes_after_what_is_stored_in_order() {
    let mut f = relinked(13);
    f.run();
    assert_eq!(f.times(&a()), (1..=13).collect::<Vec<_>>());
}

#[test]
fn placed_messages_are_read_as_the_phone_says() {
    let mut f = relinked(13);
    let unread = |mut m: Message| {
        m.phone_unread = m.sent_at >= 12;
        m
    };
    {
        let mut archived = f.backend.archived.borrow_mut();
        let chat = archived.get_mut(&a()).unwrap();
        *chat = chat.drain(..).map(unread).collect();
    }
    let cursor = f.stored(&a())[3].seq.unwrap();
    f.app
        .stores
        .conversations
        .update(|c| c.set_read_cursors([(a(), cursor)]));
    f.run();
    let conversations = f.app.stores.conversations.get();
    assert_eq!(conversations.unread(&a()).count, 2);
    drop(conversations);
    assert!(f.stored(&a()).iter().all(|m| !m.phone_unread));
}

#[test]
fn placed_messages_the_phone_had_not_read_count_even_under_the_read_position() {
    let mut f = Fixture::new();
    f.backend
        .archive_id
        .always(Ok(Some("archive-2".to_owned())));
    f.store(vec![in_chat(&a(), 1), in_chat(&a(), 2), in_chat(&a(), 5)]);
    let mut archive = run_of(&a(), 1, 5);
    archive[2].phone_unread = true;
    archive[3].phone_unread = true;
    f.serve(&a(), archive);
    let cursor = f.stored(&a())[2].seq.unwrap();
    f.app
        .stores
        .conversations
        .update(|c| c.set_read_cursors([(a(), cursor)]));
    f.run();
    assert_eq!(f.app.stores.conversations.get().unread(&a()).count, 3);
}

#[test]
fn a_chat_that_got_messages_shows_its_preview_and_reads_its_window_again() {
    let mut f = relinked(6);
    let open = f.history.open(&a());
    f.time.block_on(open);
    let shown = |f: &Fixture| -> Vec<MessageId> {
        let messages = f.app.stores.messages.get();
        let window = messages.window(&a()).unwrap();
        window.messages().iter().map(|m| m.id.clone()).collect()
    };
    assert_eq!(shown(&f).len(), 4);
    f.run();
    assert_eq!(shown(&f).len(), 6);
    let conversations = f.app.stores.conversations.get();
    assert_eq!(conversations.last_message(&a()).map(|m| m.sent_at), Some(6));
}

#[test]
fn stop_lets_the_page_in_hand_finish_and_a_later_start_goes_on() {
    let mut f = Fixture::new();
    f.serve_both();
    let gate = f.hold_page();
    let running = f.begin();
    let stop = f.import.stop();
    let stopped = f.spawn(stop);
    assert!(!stopped.get());
    f.release(gate);
    f.time.advance(Duration::from_secs(1));
    assert!(stopped.get() && running.get());
    assert_eq!(f.times(&a()), [3, 4]);
    f.run();
    assert_eq!(f.times(&a()), [1, 2, 3, 4]);
    assert_eq!(f.progress(), done(8));
}

#[test]
fn a_seq_is_not_needed_from_the_archive() {
    let mut f = Fixture::new();
    f.serve(
        &a(),
        vec![Message {
            seq: Some(Seq::from(999)),
            ..in_chat(&a(), 1)
        }],
    );
    f.run();
    assert_eq!(f.stored(&a()).len(), 1);
}
