//! Opening a chat, paging it, jumping around it, and the archive behind it.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_channel::oneshot;
use snowdrop_core::archive::Step;
use snowdrop_core::backend::{Feature, HistoryBoundary, HistoryQuery};
use snowdrop_core::records::MemoryRecords;
use snowdrop_core::services::App;
use snowdrop_core::services::deleted_messages::DeletedMessages;
use snowdrop_core::services::early::Early;
use snowdrop_core::services::history::{HistoryService, Limits};
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact, message};
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::{ConversationKind, Millis};
use snowdrop_domain::message::{Attachment, MessageKind, MessageStatus, Reaction, StickerContent};
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId, Seq};
use snowdrop_history::{Batch, From};

const NOW: Millis = 1_790_000_000_000;

fn chat() -> ConversationId {
    ConversationId::group("default")
}

fn other(name: &str) -> ConversationId {
    ConversationId::group(name)
}

/// `count` messages from someone else, sent at 1, 2, ..., each with its archive cursor.
fn archive(count: i64) -> Vec<Message> {
    (1..=count).map(archived).collect()
}

fn archived(at: i64) -> Message {
    Message {
        seq: None,
        history_cursor: Some(format!("snapshot:{at}")),
        body: format!("message {at}"),
        ..message("ana", at)
    }
}

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    early: Rc<Early>,
    deleted: DeletedMessages,
    records: Rc<MemoryRecords>,
    purges: Rc<Cell<usize>>,
    history: HistoryService,
}

impl Fixture {
    fn with(features: &[Feature], limits: Limits) -> Self {
        let time = TestRuntime::starting_at(NOW);
        let backend = FakeBackend::new(contact("me"), features.iter().copied());
        let app = app(&time, &backend);
        let early = Rc::new(Early::default());
        let records = Rc::new(MemoryRecords::default());
        let deleted = DeletedMessages::new(
            Rc::clone(&records) as _,
            || "demo".to_owned(),
            time.runtime.clone(),
        );
        let purges = Rc::new(Cell::new(0));
        let counted = Rc::clone(&purges);
        let history = HistoryService::new(
            Rc::clone(&app),
            Rc::clone(&early),
            deleted.clone(),
            move || counted.set(counted.get() + 1),
            limits,
        );
        Self {
            time,
            backend,
            app,
            early,
            deleted,
            records,
            purges,
            history,
        }
    }

    /// Pages of 20, with a backend that has history of its own.
    fn new() -> Self {
        Self::with(
            &[Feature::History],
            Limits {
                page: 20,
                ..Limits::default()
            },
        )
    }

    fn local_only() -> Self {
        Self::with(
            &[],
            Limits {
                page: 20,
                ..Limits::default()
            },
        )
    }

    fn store(&mut self, messages: Vec<Message>) {
        let write = self
            .app
            .archive
            .run(move |h| h.upsert_many(messages, Batch::Newer, |held, _| held));
        self.time.block_on(write).unwrap();
    }

    fn serve(&self, chat: &ConversationId, messages: Vec<Message>) {
        self.backend
            .archived
            .borrow_mut()
            .insert(chat.clone(), messages);
    }

    fn stored(&mut self) -> Vec<Message> {
        let read = self
            .app
            .archive
            .run(|h| h.page(&chat(), From::Oldest, 10_000));
        self.time.block_on(read).unwrap()
    }

    fn find(&mut self, id: &MessageId) -> Option<Message> {
        self.stored().into_iter().find(|m| m.id == *id)
    }

    fn open(&mut self, chat: &ConversationId) {
        let work = self.history.open(chat);
        self.time.block_on(work);
    }

    fn older(&mut self) {
        let work = self.history.load_older(&chat());
        self.time.block_on(work);
    }

    fn newer(&mut self) {
        let work = self.history.load_newer(&chat());
        self.time.block_on(work);
    }

    fn present(&mut self) {
        let work = self.history.jump_to_present(&chat());
        self.time.block_on(work);
    }

    fn jump(&mut self, id: &MessageId) -> bool {
        let work = self.history.jump_to(&chat(), id);
        self.time.block_on(work)
    }

    /// Starts `work` without waiting for it.
    fn begin<T: 'static>(&mut self, work: impl Future<Output = T> + 'static) -> Rc<Cell<bool>> {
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

    /// The backend's next page waits for this.
    fn hold_page(&self) -> oneshot::Sender<()> {
        let (release, gate) = oneshot::channel();
        self.backend.page_gates.borrow_mut().push_back(gate);
        release
    }

    fn release(&mut self, gate: oneshot::Sender<()>) {
        // The load that waited may have been dropped.
        let _ = gate.send(());
        self.time.settle();
    }

    fn shown(&self) -> Vec<Millis> {
        let messages = self.app.stores.messages.get();
        let window = messages.window(&chat());
        window.map_or_else(Vec::new, |w| {
            w.messages().iter().map(|m| m.sent_at).collect()
        })
    }

    fn shown_messages(&self) -> Vec<Message> {
        let messages = self.app.stores.messages.get();
        let window = messages.window(&chat()).unwrap();
        window.messages().iter().map(|m| (**m).clone()).collect()
    }

    /// Whether the chat has a window, and it is loaded.
    fn loaded(&self, chat: &ConversationId) -> Option<bool> {
        self.app
            .stores
            .messages
            .get()
            .window(chat)
            .map(|w| w.loaded)
    }

    /// (has more before, has more after, at the present, loading)
    fn flags(&self) -> (bool, bool, bool, bool) {
        let messages = self.app.stores.messages.get();
        let w = messages.window(&chat()).unwrap();
        (w.has_more_before, w.has_more_after, w.at_present, w.loading)
    }

    fn queries(&self) -> Vec<HistoryQuery> {
        let queries = self.backend.history_queries.borrow();
        queries.iter().map(|(_, q)| q.clone()).collect()
    }
}

fn span(from: i64, to: i64) -> Vec<Millis> {
    (from..=to).collect()
}

#[test]
fn passes_the_boundary_and_any_persisted_cursor_to_the_backend() {
    for cursor in [None, Some("snapshot:9007199254740993".to_owned())] {
        let mut f = Fixture::new();
        let row = Message {
            history_cursor: cursor.clone(),
            ..archived(1000)
        };
        f.store(vec![row.clone()]);
        f.open(&chat());
        let boundary = HistoryBoundary {
            cursor,
            id: row.id,
            sent_at: 1000,
        };
        assert_eq!(
            f.queries(),
            [HistoryQuery {
                before: Some(boundary),
                limit: 19
            }]
        );
    }
}

#[test]
fn an_empty_chat_asks_for_its_newest_page() {
    let mut f = Fixture::new();
    f.open(&chat());
    assert_eq!(
        f.queries(),
        [HistoryQuery {
            before: None,
            limit: 20
        }]
    );
    assert_eq!(f.loaded(&chat()), Some(true));
    assert_eq!(f.flags(), (false, false, true, false));
}

#[test]
fn a_full_page_from_here_asks_nobody() {
    let mut f = Fixture::new();
    f.store(archive(25));
    f.open(&chat());
    assert_eq!(f.shown(), span(6, 25));
    assert_eq!(f.flags(), (true, false, true, false));
    assert!(f.queries().is_empty());
}

#[test]
fn applies_what_was_held_for_a_message_the_archive_brings_much_later() {
    let mut f = Fixture::new();
    let (old, reacted) = (archived(500), archived(600));
    {
        let mut ops = f.early.ops.borrow_mut();
        ops.hold(old.id.clone(), Arc::new(|m| m.deleted = true), NOW);
        let react = |m: &mut Message| {
            m.reactions.push(Reaction {
                emoji: "👍".to_owned(),
                author_id: "ana".into(),
                at: 5,
            });
        };
        ops.hold(reacted.id.clone(), Arc::new(react), NOW);
    }
    f.time.advance(Duration::from_secs(6 * 60 * 60));
    f.serve(&chat(), vec![old.clone(), reacted.clone()]);
    f.open(&chat());
    assert!(f.find(&old.id).unwrap().deleted);
    assert_eq!(f.find(&reacted.id).unwrap().reactions.len(), 1);
    assert!(f.shown_messages()[0].deleted);
    // Spent: applying again finds nothing.
    let mut again = [archived(500)];
    let _ = f.early.ops.borrow_mut().apply(&mut again, NOW);
    assert!(!again[0].deleted);
}

#[test]
fn what_was_held_is_kept_when_the_page_cannot_be_stored() {
    let mut f = Fixture::new();
    let old = archived(500);
    let delete = Arc::new(|m: &mut Message| m.deleted = true);
    f.early.ops.borrow_mut().hold(old.id.clone(), delete, NOW);
    f.serve(&chat(), vec![old.clone()]);
    // The chat's own history is read, then the page is written.
    f.app.archive.script([Step::Pass, Step::Fail]);
    f.open(&chat());
    assert!(f.stored().is_empty());
    f.open(&chat());
    assert!(f.find(&old.id).unwrap().deleted);
}

#[test]
fn never_shows_a_stored_message_past_its_expiry_and_has_it_purged() {
    let mut f = Fixture::local_only();
    let due = Message {
        expires_at: Some(NOW),
        ..archived(500)
    };
    let live = Message {
        expires_at: Some(NOW + 60_000),
        ..archived(600)
    };
    f.store(vec![due, live]);
    f.open(&chat());
    assert_eq!(f.shown(), [600]);
    assert!(f.purges.get() > 0);
}

#[test]
fn never_shows_a_fetched_message_past_its_expiry_and_has_it_purged() {
    let mut f = Fixture::new();
    let due = Message {
        expires_at: Some(NOW - 1000),
        ..archived(500)
    };
    let live = Message {
        expires_at: Some(NOW + 60_000),
        ..archived(600)
    };
    f.serve(&chat(), vec![due, live]);
    f.open(&chat());
    assert_eq!(f.shown(), [600]);
    assert_eq!(f.purges.get(), 1);
}

#[test]
fn a_load_finishing_after_its_chat_was_closed_and_reopened_changes_nothing() {
    let mut f = Fixture::with(&[Feature::History], Limits { page: 20, open: 1 });
    f.serve(&chat(), archive(3));
    let (first, second) = (f.hold_page(), f.hold_page());
    let opening = f.history.open(&chat());
    let first_done = f.begin(opening);
    f.open(&other("b")); // closes the first while its page is on the way
    let again = f.history.open(&chat());
    let again_done = f.begin(again);
    f.release(first);
    assert!(first_done.get());
    assert_eq!(f.loaded(&chat()), Some(false));
    assert!(f.flags().3);
    assert!(!again_done.get());
    f.release(second);
    assert!(again_done.get());
    assert_eq!(f.loaded(&chat()), Some(true));
    assert_eq!(f.shown(), [1, 2, 3]);
}

/// A sticker as it was stored before stickers had their own field.
fn legacy() -> Message {
    Message {
        body: "🌸".to_owned(),
        attachments: vec![Attachment {
            id: "history:snapshot:10:sticker:0".to_owned(),
            content_type: "image/webp".to_owned(),
            ..Attachment::default()
        }],
        reactions: vec![Reaction {
            emoji: "👍".to_owned(),
            author_id: "bo".into(),
            at: 5,
        }],
        history_cursor: Some("snapshot:10".to_owned()),
        status: MessageStatus::Read,
        ..archived(1000)
    }
}

fn reread(row: &Message) -> Message {
    Message {
        body: String::new(),
        attachments: Vec::new(),
        reactions: Vec::new(),
        status: MessageStatus::Sent,
        sticker: Some(StickerContent {
            pack_id: "0102".to_owned(),
            sticker_id: 3,
            emoji: Some("🌸".to_owned()),
            url: None,
            backup_attachment: Some(row.attachments[0].clone()),
        }),
        ..row.clone()
    }
}

fn with_archive() -> Fixture {
    Fixture::with(&[Feature::HistoryArchive], Limits::default())
}

/// The messages asked to be read again, one line for each time.
fn rereads(f: &Fixture) -> Vec<String> {
    let mut asked = f.backend.take_asked();
    asked.retain(|c| c.starts_with("reread"));
    asked
}

#[test]
fn upgrades_an_old_stored_sticker_keeping_every_local_field() {
    let mut f = with_archive();
    f.store(vec![legacy()]);
    let before = f.find(&legacy().id).unwrap();
    f.backend.reread_archive.always(Ok(vec![reread(&legacy())]));
    f.open(&chat());
    assert_eq!(rereads(&f).len(), 1);
    let shown = f.shown_messages().remove(0);
    assert_eq!(shown.sticker.as_ref().unwrap().sticker_id, 3);
    assert!(shown.attachments.is_empty());
    assert_eq!(shown.body, "");
    let stored = f.find(&legacy().id).unwrap();
    assert_eq!(stored, shown);
    assert_eq!(stored.seq, before.seq);
    assert_eq!(stored.status, MessageStatus::Read);
    assert_eq!(stored.reactions, before.reactions);
    assert_eq!(stored.history_cursor.as_deref(), Some("snapshot:10"));
}

#[test]
fn leaves_a_sticker_the_archive_cannot_supply_and_does_not_ask_again() {
    let mut f = with_archive();
    f.store(vec![legacy()]);
    f.open(&chat());
    f.present();
    let shown = f.shown_messages();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].body, "🌸");
    assert_eq!(shown[0].attachments, legacy().attachments);
    assert_eq!(shown[0].sticker, None);
    assert_eq!(rereads(&f).len(), 1);
}

#[test]
fn asks_no_archive_where_there_is_none() {
    let mut f = Fixture::new();
    f.store(vec![legacy()]);
    f.open(&chat());
    assert_eq!(f.shown(), [1000]);
    assert!(rereads(&f).is_empty());
}

#[test]
fn keeps_the_row_when_reading_it_again_fails_and_asks_only_for_old_ones() {
    let mut f = with_archive();
    f.store(vec![archived(900), legacy()]);
    f.backend
        .reread_archive
        .always(Err(snowdrop_core::Error::new(
            snowdrop_core::ErrorKind::Io,
            "archive unavailable",
        )));
    f.open(&chat());
    assert_eq!(f.shown(), [900, 1000]);
    assert_eq!(rereads(&f), [format!("reread {}", legacy().id.as_str())]);
}

#[test]
fn loads_the_newest_page_and_then_older_ones_from_the_backend() {
    let mut f = Fixture::new();
    f.serve(&chat(), archive(55));
    f.open(&chat());
    assert_eq!(f.shown(), span(36, 55));
    for _ in 0..10 {
        if f.flags().0 {
            f.older();
        }
    }
    assert_eq!(f.shown(), span(1, 55));
    assert_eq!(f.flags(), (false, false, true, false));
    assert_eq!(f.queries().len(), 3);
}

#[test]
fn what_it_backfills_counts_as_a_chat_already_answered_in() {
    let mut f = Fixture::new();
    let mine = Message {
        author_id: "me".into(),
        ..archived(1)
    };
    f.app.stores.session.update(|s| s.me = Some(contact("me")));
    f.serve(&chat(), vec![mine]);
    f.open(&chat());
    assert!(f.app.stores.local.get().accepted_here(&chat()));
}

#[test]
fn never_backfills_a_deleted_request() {
    let mut f = Fixture::new();
    f.serve(&chat(), archive(3));
    f.app.stores.local.update(|l| l.mark_deleted(&chat(), NOW));
    f.open(&chat());
    f.older();
    assert!(f.queries().is_empty());
    assert!(f.stored().is_empty());
}

#[test]
fn a_request_deleted_while_its_page_was_on_the_way_stays_deleted() {
    let mut f = Fixture::new();
    f.serve(&chat(), archive(3));
    let gate = f.hold_page();
    let opening = f.history.open(&chat());
    f.begin(opening);
    f.app.stores.local.update(|l| l.mark_deleted(&chat(), NOW));
    f.release(gate);
    assert!(f.stored().is_empty());
}

#[test]
fn jumps_to_an_old_message_pages_forward_and_returns_to_the_present() {
    let mut f = Fixture::local_only();
    f.store(archive(100));
    f.open(&chat());
    let target = archived(30).id;
    assert!(f.jump(&target));
    assert_eq!(f.shown(), span(20, 40));
    assert_eq!(f.flags(), (true, true, false, false));

    // A live message is not spliced into a detached window.
    f.store(vec![archived(101)]);
    let live = f.stored().pop().unwrap();
    f.app.stores.messages.update(|m| m.append_live(live));
    assert!(!f.shown().contains(&101));

    // Paging forward reaches the present.
    for _ in 0..10 {
        if !f.flags().2 {
            f.newer();
        }
    }
    assert_eq!(f.shown(), span(20, 101));
    assert!(f.flags().2);

    assert!(f.jump(&target));
    f.present();
    assert_eq!(f.shown(), span(82, 101));
    assert!(f.flags().2);
    assert!(!f.jump(&MessageId::new(&ContactId::from("nobody"), 1)));
    assert_eq!(f.shown(), span(82, 101));
}

#[test]
fn a_jump_that_reaches_the_end_shows_the_present() {
    let mut f = Fixture::local_only();
    f.store(archive(30));
    assert!(f.jump(&archived(28).id));
    assert_eq!(f.shown(), span(18, 30));
    assert_eq!(f.flags(), (true, false, true, false));
}

#[test]
fn a_jump_with_a_backend_history_may_have_more_before() {
    let mut f = Fixture::new();
    f.store(archive(3));
    assert!(f.jump(&archived(2).id));
    assert_eq!(f.flags(), (true, false, true, false));
}

#[test]
fn a_jump_refuses_a_message_of_another_chat_or_one_past_its_time() {
    let mut f = Fixture::local_only();
    let due = Message {
        expires_at: Some(NOW - 1),
        ..archived(2)
    };
    let elsewhere = Message {
        conversation_id: other("b"),
        ..archived(3)
    };
    f.store(vec![archived(1), due.clone(), elsewhere.clone()]);
    assert!(!f.jump(&elsewhere.id));
    assert!(!f.jump(&due.id));
    assert_eq!(f.loaded(&chat()), None);
    assert_eq!(f.purges.get(), 1);
}

#[test]
fn jumps_to_the_first_message_from_someone_else_after_the_read_position() {
    let mut f = Fixture::local_only();
    let mine = Message {
        author_id: "me".into(),
        ..archived(3)
    };
    let line = Message {
        kind: MessageKind::System,
        ..archived(4)
    };
    let gone = Message {
        deleted: true,
        ..archived(5)
    };
    let mut messages = vec![archived(1), archived(2), mine, line, gone];
    messages.extend((6..=60).map(archived));
    f.store(messages);
    let seqs: Vec<Seq> = f.stored().iter().map(|m| m.seq.unwrap()).collect();
    let me = Some(ContactId::from("me"));
    let jump = f.history.jump_to_first_unread(&chat(), seqs[1], me.clone());
    assert_eq!(f.time.block_on(jump), Some(archived(6).id));
    assert!(f.shown().contains(&6));
    assert!(!f.flags().2);

    // Only the user's own after it: the first of those.
    let jump = f
        .history
        .jump_to_first_unread(&chat(), seqs[58], Some("ana".into()));
    assert_eq!(f.time.block_on(jump), Some(archived(60).id));
    let jump = f.history.jump_to_first_unread(&chat(), seqs[59], me);
    assert_eq!(f.time.block_on(jump), None);
}

/// However little of the chat is loaded.
#[test]
fn finds_the_first_message_of_a_chat() {
    let mut f = Fixture::local_only();
    let first = f.history.first_message(&chat());
    assert_eq!(f.time.block_on(first), None);
    f.store((1..=60).map(archived).collect::<Vec<_>>());
    f.open(&chat());
    assert!(!f.shown().contains(&1));
    let first = f.history.first_message(&chat());
    assert_eq!(f.time.block_on(first), Some(archived(1).id));
}

#[test]
fn notes_the_read_position_on_open_and_keeps_it_while_reading_goes_on() {
    let mut f = Fixture::local_only();
    f.app.stores.conversations.update(|c| c.upsert(group()));
    let cursor = |f: &Fixture, at: i32| {
        f.app
            .stores
            .conversations
            .update(|c| c.set_read_cursors([(chat(), Seq::from(at))]));
    };
    cursor(&f, 4);
    f.open(&chat());
    cursor(&f, 9);
    assert_eq!(
        f.app.stores.ui.get().unread_marker(&chat()),
        Some(Seq::from(4))
    );
}

fn group() -> Conversation {
    Conversation {
        id: chat(),
        kind: ConversationKind::Group,
        title: "Crux".to_owned(),
        description: None,
        avatar_url: None,
        avatar_version: None,
        member_ids: Vec::new(),
        admin_ids: Vec::new(),
        expire_timer_sec: 0,
        last_activity_at: 0,
        history_archived: false,
        history_has_messages: false,
        history_unreadable: false,
        blocked: false,
        left: false,
        pending_member_ids: None,
        requesting_member_ids: None,
        banned_ids: None,
        permissions: None,
        invite_link: None,
        member_labels: None,
    }
}

#[test]
fn loads_asked_for_together_are_one() {
    let mut f = Fixture::new();
    f.serve(&chat(), archive(60));
    f.open(&chat());
    let gate = f.hold_page();
    let first = f.history.load_older(&chat());
    let second = f.history.load_older(&chat());
    let (first, second) = (f.begin(first), f.begin(second));
    assert!(!first.get() && !second.get());
    f.release(gate);
    assert!(first.get() && second.get());
    assert_eq!(f.queries().len(), 2);
    assert_eq!(f.shown(), span(21, 60));
    // Done with: the next one is its own.
    f.older();
    assert_eq!(f.shown(), span(1, 60));
}

#[test]
fn opening_twice_reads_one_page() {
    let mut f = Fixture::new();
    let gate = f.hold_page();
    f.serve(&chat(), archive(3));
    let first = f.history.open(&chat());
    let second = f.history.open(&chat());
    let (first, second) = (f.begin(first), f.begin(second));
    assert!(!first.get() && !second.get());
    f.release(gate);
    assert!(first.get() && second.get());
    assert_eq!(f.queries().len(), 1);
}

#[test]
#[allow(clippy::many_single_char_names, reason = "chats in the order opened")]
fn closes_the_chat_longest_not_opened_past_the_cap() {
    let mut f = Fixture::with(&[], Limits { page: 20, open: 3 });
    let [a, b, c, d, e] = ["a", "b", "c", "d", "e"].map(other);
    for chat in [&a, &b, &c, &d] {
        f.open(chat);
    }
    assert_eq!(f.loaded(&a), None);
    for chat in [&b, &c, &d] {
        assert_eq!(f.loaded(chat), Some(true));
    }
    f.open(&a);
    assert_eq!(f.loaded(&a), Some(true));
    assert_eq!(f.loaded(&b), None);
    f.open(&c); // now the newest: `d` is the oldest
    f.open(&e);
    assert_eq!(f.loaded(&d), None);
    assert_eq!(f.loaded(&b), None);
    for chat in [&c, &a, &e] {
        assert_eq!(f.loaded(chat), Some(true));
    }
}

#[test]
fn opening_the_open_chat_again_leaves_it_as_it_is() {
    let mut f = Fixture::with(&[], Limits { page: 20, open: 1 });
    f.store(archive(60));
    f.open(&chat());
    f.older();
    f.open(&chat());
    assert_eq!(f.shown(), span(21, 60));
}

#[test]
fn takes_in_what_arrives_while_a_jump_or_a_newer_page_reaches_the_present() {
    let mut f = Fixture::local_only();
    f.store(archive(30));
    let (release, held) = oneshot::channel();
    f.app.archive.script([Step::Pass, Step::Hold(held)]);
    let jump = f.history.jump_to(&chat(), &archived(28).id);
    f.begin(jump);
    f.store(vec![archived(31)]);
    f.release(release);
    assert_eq!(f.shown(), span(18, 31));

    assert!(f.jump(&archived(12).id));
    let (release, held) = oneshot::channel();
    f.app.archive.script([Step::Hold(held)]);
    let newer = f.history.load_newer(&chat());
    f.begin(newer);
    f.store(vec![archived(32)]);
    f.release(release);
    assert_eq!(f.shown(), span(2, 32));
}

#[test]
fn there_is_nothing_newer_than_the_present() {
    let mut f = Fixture::local_only();
    f.store(archive(3));
    f.open(&chat());
    let (_never, held) = oneshot::channel();
    f.app.archive.script([Step::Hold(held)]);
    let newer = f.history.load_newer(&chat());
    assert!(f.begin(newer).get());
}

#[test]
fn reload_reads_a_window_at_the_present_again_and_no_other() {
    let mut f = Fixture::local_only();
    f.store((2..=40).map(archived).collect());
    let reload = f.history.reload(&chat());
    f.time.block_on(reload);
    assert_eq!(f.loaded(&chat()), None);

    f.open(&chat());
    f.app
        .stores
        .messages
        .update(|m| m.remove(&chat(), &[archived(30).id]));
    let reload = f.history.reload(&chat());
    f.time.block_on(reload);
    assert!(f.shown().contains(&30));

    assert!(f.jump(&archived(10).id));
    let before = f.shown();
    let reload = f.history.reload(&chat());
    f.time.block_on(reload);
    assert_eq!(f.shown(), before);
}

#[test]
fn keeps_a_message_that_arrives_while_the_chat_is_opening() {
    let mut f = Fixture::new();
    f.store(archive(3));
    let gate = f.hold_page();
    f.serve(&chat(), archive(3));
    let opening = f.history.open(&chat());
    let done = f.begin(opening);
    f.store(vec![archived(5000)]);
    f.release(gate);
    assert!(done.get());
    assert_eq!(f.shown(), [1, 2, 3, 5000]);
    assert_eq!(f.flags(), (false, false, true, false));
}

#[test]
fn takes_in_everything_that_arrived_while_loading_a_page_at_a_time() {
    let mut f = Fixture::new();
    let gate = f.hold_page();
    f.serve(&chat(), archive(3));
    let opening = f.history.open(&chat());
    f.begin(opening);
    f.store((10..=60).map(archived).collect());
    f.release(gate);
    let mut want = span(1, 3);
    want.extend(span(10, 60));
    assert_eq!(f.shown(), want);
}

#[test]
fn a_jump_during_a_page_load_supersedes_it() {
    let mut f = Fixture::new();
    f.store((100..=129).map(archived).collect());
    f.serve(&chat(), (1..=129).map(archived).collect());
    f.open(&chat());
    let gate = f.hold_page();
    let older = f.history.load_older(&chat());
    let older = f.begin(older);
    assert!(!older.get());
    assert!(f.jump(&archived(100).id));
    assert!(older.get());
    f.release(gate);
    assert_eq!(f.shown(), span(100, 110));
    assert_eq!(f.flags(), (true, true, false, false));
}

#[test]
fn returning_to_the_present_during_a_page_load_still_happens() {
    let mut f = Fixture::new();
    f.store((100..=199).map(archived).collect());
    f.serve(&chat(), (1..=199).map(archived).collect());
    f.open(&chat());
    assert!(f.jump(&archived(105).id));
    let gate = f.hold_page();
    let older = f.history.load_older(&chat());
    let older = f.begin(older);
    assert!(!older.get());
    f.present();
    f.release(gate);
    assert!(older.get());
    assert_eq!(f.shown(), span(180, 199));
    assert_eq!(f.flags(), (true, false, true, false));
}

#[test]
fn shows_loading_until_the_load_is_done() {
    let mut f = Fixture::new();
    f.serve(&chat(), archive(3));
    let gate = f.hold_page();
    let opening = f.history.open(&chat());
    f.begin(opening);
    assert!(f.flags().3);
    f.release(gate);
    assert!(!f.flags().3);
}

#[test]
fn a_load_that_supersedes_another_keeps_the_chat_loading() {
    let mut f = Fixture::new();
    f.serve(&chat(), archive(3));
    let (first, second) = (f.hold_page(), f.hold_page());
    let opening = f.history.open(&chat());
    f.begin(opening);
    let again = f.history.jump_to_present(&chat());
    f.begin(again);
    assert!(f.flags().3);
    f.release(first);
    f.release(second);
    assert!(!f.flags().3);
}

#[test]
fn a_load_nobody_waits_for_still_runs() {
    let mut f = Fixture::new();
    f.serve(&chat(), archive(3));
    drop(f.history.open(&chat()));
    f.time.settle();
    assert_eq!(f.shown(), [1, 2, 3]);
}

/// A message deleted for me does not come back from the backend's history.
#[test]
fn leaves_deleted_messages_out_of_older_pages_also_after_a_restart() {
    let mut f = Fixture::new();
    f.store((4..=6).map(archived).collect());
    f.serve(&chat(), archive(6));
    f.deleted.add_messages(&[archived(3).id]);
    let restarted = DeletedMessages::new(
        Rc::clone(&f.records) as _,
        || "demo".to_owned(),
        f.time.runtime.clone(),
    );
    f.history = HistoryService::new(
        Rc::clone(&f.app),
        Rc::clone(&f.early),
        restarted,
        || {},
        Limits::default(),
    );
    f.open(&chat());
    assert_eq!(f.shown(), [1, 2, 4, 5, 6]);
    assert_eq!(f.stored().len(), 5);
}

#[test]
fn a_page_of_nothing_but_deleted_messages_does_not_end_the_paging() {
    let mut f = Fixture::with(
        &[Feature::History],
        Limits {
            page: 5,
            ..Limits::default()
        },
    );
    f.store(vec![archived(7), archived(8)]);
    f.serve(&chat(), archive(8));
    let ids: Vec<MessageId> = (4..=6).map(|at| archived(at).id).collect();
    f.deleted.add_messages(&ids);
    f.open(&chat());
    assert_eq!(
        f.stored().iter().map(|m| m.sent_at).collect::<Vec<_>>(),
        [1, 2, 3, 7, 8]
    );
    assert_eq!(f.shown(), [1, 2, 3, 7, 8]);
    assert_eq!(f.queries().len(), 2);
}

#[test]
fn a_cleared_chat_ends_at_its_mark() {
    let mut f = Fixture::new();
    f.serve(&chat(), archive(50));
    f.deleted.clear_up_to(&chat(), 50, None);
    f.open(&chat());
    assert!(f.stored().is_empty());
    assert!(!f.flags().0);
    assert_eq!(f.queries().len(), 1);
}
