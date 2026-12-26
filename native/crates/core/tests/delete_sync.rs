//! "Delete for me" made on another of the user's devices, applied here.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use snowdrop_core::Result;
use snowdrop_core::backend::{ClearedChat, DeletedAttachment, DeletedForMe, Feature, MessageRef};
use snowdrop_core::records::{MemoryRecords, Records};
use snowdrop_core::services::App;
use snowdrop_core::services::attachment_cleanup::AttachmentCleanup;
use snowdrop_core::services::delete_sync::{
    CHAT_TOMBSTONES_MAX, DeleteSyncService, RemovalHooks, chat_tombstones,
};
use snowdrop_core::services::deleted_messages::DeletedMessages;
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Attachment, MessageKind};
use snowdrop_domain::{ConversationId, Message, MessageId};

#[derive(Default)]
struct Hooks {
    announced: RefCell<Vec<MessageId>>,
    purged: RefCell<Vec<MessageId>>,
    previews: RefCell<Vec<MessageId>>,
}

impl RemovalHooks for Hooks {
    fn announce_removed(&self, message: &Message) {
        self.announced.borrow_mut().push(message.id.clone());
    }

    fn remember_purged(&self, id: &MessageId) {
        self.purged.borrow_mut().push(id.clone());
    }

    fn preview_after_removal(
        &self,
        _chat: ConversationId,
        removed: MessageId,
    ) -> LocalBoxFuture<'static, Result<()>> {
        self.previews.borrow_mut().push(removed);
        async { Ok(()) }.boxed_local()
    }
}

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    deleted: DeletedMessages,
    cleanup: AttachmentCleanup,
    hooks: Rc<Hooks>,
    service: DeleteSyncService,
}

fn conv() -> ConversationId {
    ConversationId::direct(&"ana".into())
}

fn elsewhere() -> ConversationId {
    ConversationId::direct(&"bo".into())
}

fn key(author: &str, sent_at: Millis) -> MessageRef {
    MessageRef {
        author: author.into(),
        sent_at,
    }
}

fn from_ana(sent_at: Millis) -> Message {
    Message {
        body: "hello".into(),
        ..Message::new(conv(), "ana".into(), sent_at)
    }
}

fn system(sent_at: Millis) -> Message {
    Message {
        id: MessageId::system(&"me".into(), sent_at, "timer"),
        kind: MessageKind::System,
        ..Message::new(conv(), "me".into(), sent_at)
    }
}

fn pending(sent_at: Millis) -> Message {
    Message {
        id: MessageId::pending("n-1"),
        ..Message::new(conv(), "me".into(), sent_at)
    }
}

fn named(sent_ats: &[Millis]) -> DeletedForMe {
    DeletedForMe {
        messages: sent_ats
            .iter()
            .map(|&at| (conv(), key("ana", at)))
            .collect(),
        ..DeletedForMe::default()
    }
}

fn clear(newest: &[Millis], whole: bool, lasting: &[Millis]) -> DeletedForMe {
    let refs = |list: &[Millis]| list.iter().map(|&at| key("ana", at)).collect();
    DeletedForMe {
        chats: vec![ClearedChat {
            chat: conv(),
            newest: refs(newest),
            newest_lasting: refs(lasting),
            whole,
        }],
        ..DeletedForMe::default()
    }
}

impl Fixture {
    fn new() -> Self {
        let time = TestRuntime::starting_at(1_000_000);
        let backend = FakeBackend::new(contact("me"), [Feature::AttachmentDelete]);
        let app = app(&time, &backend);
        app.stores.session.update(|s| s.me = Some(contact("me")));
        let records = Rc::new(MemoryRecords::default()) as Rc<dyn Records>;
        let deleted = DeletedMessages::new(records, || "demo".into(), time.runtime.clone());
        let cleanup = AttachmentCleanup::new(Rc::clone(&app));
        let hooks = Rc::new(Hooks::default());
        let service = DeleteSyncService::new(
            Rc::clone(&app),
            deleted.clone(),
            cleanup.clone(),
            Rc::clone(&hooks) as Rc<dyn RemovalHooks>,
        );
        Self {
            time,
            backend,
            app,
            deleted,
            cleanup,
            hooks,
            service,
        }
    }

    /// Stored, shown in an open window and counted, as a live message is.
    fn arrive(&mut self, messages: impl IntoIterator<Item = Message>) {
        for message in messages {
            let chat = message.conversation_id.clone();
            let work = self
                .app
                .archive
                .run(move |h| h.upsert(message, |_, new| new));
            let stored = self.time.block_on(work).unwrap().message;
            self.app.stores.messages.update(|m| {
                if m.window(&chat).is_none() {
                    m.replace_window(&chat, Vec::new(), false, false);
                }
                m.append_live(stored.clone());
            });
            self.app.stores.conversations.update(|c| {
                if stored.author_id.as_str() != "me" {
                    c.apply_incoming(&stored, &"me".into());
                }
                c.note_latest(Rc::new(stored));
            });
        }
    }

    fn receive_from_ana(&mut self, sent_ats: &[Millis]) {
        self.arrive(sent_ats.iter().map(|&at| from_ana(at)));
    }

    fn apply(&mut self, what: DeletedForMe) {
        let service = self.service.clone();
        self.time.block_on(async move { service.apply(what).await });
        self.time.settle();
    }

    fn stored(&mut self, chat: ConversationId) -> Vec<Millis> {
        let work = self
            .app
            .archive
            .run(move |h| h.page(&chat, snowdrop_history::From::Newest, 500));
        let page = self.time.block_on(work).unwrap();
        page.iter().map(|m| m.sent_at).collect()
    }

    fn shown(&self) -> Vec<Millis> {
        let messages = self.app.stores.messages.get();
        let window = messages.window(&conv());
        let all = window
            .map(snowdrop_core::stores::messages::Window::messages)
            .unwrap_or_default();
        all.iter().map(|m| m.sent_at).collect()
    }

    fn unread(&self) -> u32 {
        self.app.stores.conversations.get().unread(&conv()).count
    }

    fn window_changes(&self) -> (Rc<Cell<u32>>, snowdrop_core::Subscription) {
        let count = Rc::new(Cell::new(0));
        let seen = Rc::clone(&count);
        let watch = self
            .app
            .stores
            .messages
            .subscribe(move || seen.set(seen.get() + 1));
        (count, watch)
    }
}

#[test]
fn a_named_message_leaves_the_window_the_history_and_the_preview() {
    let mut f = Fixture::new();
    f.receive_from_ana(&[1, 2, 3]);
    f.apply(named(&[3]));
    assert_eq!(f.stored(conv()), [1, 2]);
    assert_eq!(f.shown(), [1, 2]);
    assert_eq!(f.unread(), 2);
    let gone = MessageId::new(&"ana".into(), 3);
    for seen in [&f.hooks.announced, &f.hooks.purged, &f.hooks.previews] {
        assert_eq!(*seen.borrow(), std::slice::from_ref(&gone));
    }
    assert!(f.deleted.is_tombstoned(&gone));
}

#[test]
fn one_not_found_or_of_another_chat_or_author_stays() {
    let mut f = Fixture::new();
    f.receive_from_ana(&[1]);
    f.apply(DeletedForMe {
        messages: vec![
            (conv(), key("ana", 99)),
            (elsewhere(), key("ana", 1)),
            (conv(), key("me", 1)),
        ],
        ..DeletedForMe::default()
    });
    assert_eq!(f.stored(conv()), [1]);
    assert!(f.hooks.announced.borrow().is_empty());
}

#[test]
fn a_message_not_here_yet_is_remembered_for_the_import() {
    let mut f = Fixture::new();
    f.apply(named(&[2]));
    assert!(f.deleted.is_deleted(&from_ana(2)));
}

/// Named newest, named lasting, whole, what is left of 1 to 4.
type Case = (
    &'static [Millis],
    &'static [Millis],
    bool,
    &'static [Millis],
);

#[test]
fn a_chat_delete_goes_up_to_the_newest_named_message_that_is_here() {
    let cases: [Case; 5] = [
        (&[3, 99], &[], false, &[4]),
        (&[99], &[], false, &[1, 2, 3, 4]),
        (&[99], &[], true, &[1, 2, 3, 4]),
        (&[99], &[2], false, &[3, 4]),
        (&[1], &[], true, &[2, 3, 4]),
    ];
    for (newest, lasting, whole, left) in cases {
        let mut f = Fixture::new();
        f.receive_from_ana(&[1, 2, 3, 4]);
        f.apply(clear(newest, whole, lasting));
        assert_eq!(f.stored(conv()), left, "{newest:?} {lasting:?} {whole}");
        assert_eq!(f.shown(), left);
    }
}

#[test]
fn only_a_whole_delete_takes_the_system_lines_and_only_with_no_real_message_left() {
    let mut f = Fixture::new();
    f.receive_from_ana(&[1, 2]);
    f.arrive([system(5)]);
    f.apply(clear(&[2], false, &[]));
    assert_eq!(f.stored(conv()), [5]);
    f.apply(clear(&[2], true, &[]));
    assert_eq!(f.stored(conv()), [0; 0]);

    let mut f = Fixture::new();
    f.receive_from_ana(&[1]);
    f.arrive([system(5)]);
    f.apply(clear(&[], true, &[]));
    assert_eq!(f.stored(conv()), [1, 5]);
    f.apply(clear(&[1], false, &[]));
    f.apply(clear(&[], true, &[]));
    assert_eq!(f.stored(conv()), [0; 0]);
    assert!(f.shown().is_empty());
}

#[test]
fn an_unsent_message_stays() {
    let mut f = Fixture::new();
    f.arrive([pending(7)]);
    f.receive_from_ana(&[1, 2]);
    f.apply(clear(&[2], true, &[]));
    assert_eq!(f.stored(conv()), [7]);

    let mut f = Fixture::new();
    f.receive_from_ana(&[1]);
    f.arrive([pending(2)]);
    f.apply(DeletedForMe {
        messages: vec![(conv(), key("me", 2)), (conv(), key("ana", 1))],
        ..DeletedForMe::default()
    });
    assert_eq!(f.stored(conv()), [2]);
}

#[test]
fn unread_follows_a_delete_of_one_and_of_a_stretch() {
    let mut f = Fixture::new();
    f.receive_from_ana(&[1, 2, 3, 4]);
    f.apply(named(&[2]));
    assert_eq!(f.unread(), 3);
    f.apply(clear(&[3], false, &[]));
    assert_eq!(f.unread(), 1);
    f.apply(clear(&[4], true, &[]));
    assert_eq!(f.unread(), 0);
}

#[test]
fn an_open_chat_changes_once_for_all_that_go_together() {
    for what in [named(&[1, 2, 3]), clear(&[3], false, &[])] {
        let mut f = Fixture::new();
        f.receive_from_ana(&[1, 2, 3, 4]);
        let (changes, _watch) = f.window_changes();
        f.apply(what);
        assert_eq!(changes.get(), 1);
        assert_eq!(f.shown(), [4]);
    }
}

#[test]
fn a_chat_with_no_window_does_not_change() {
    let mut f = Fixture::new();
    f.receive_from_ana(&[1]);
    f.app.stores.messages.update(|m| m.close_window(&conv()));
    let (changes, _watch) = f.window_changes();
    f.apply(named(&[1]));
    assert_eq!(changes.get(), 0);
    assert_eq!(f.stored(conv()), [0; 0]);
}

fn edited(sent_at: Millis, edited_at: Millis) -> Message {
    Message {
        edits: Some(1),
        edited_at: Some(edited_at),
        ..from_ana(sent_at)
    }
}

#[test]
fn an_edited_message_is_named_by_its_first_time_or_its_latest() {
    let mut f = Fixture::new();
    f.arrive([edited(1, 50), edited(2, 60), from_ana(3)]);
    f.apply(named(&[1, 60]));
    assert_eq!(f.stored(conv()), [3]);
}

#[test]
fn a_latest_time_matches_only_its_own_author_and_chat() {
    let mut f = Fixture::new();
    f.arrive([edited(1, 50)]);
    f.apply(DeletedForMe {
        messages: vec![(conv(), key("me", 50)), (elsewhere(), key("ana", 50))],
        ..DeletedForMe::default()
    });
    assert_eq!(f.stored(conv()), [1]);
}

#[test]
fn a_chat_delete_can_anchor_on_the_latest_edit() {
    let mut f = Fixture::new();
    f.arrive([edited(1, 50), from_ana(2)]);
    f.apply(clear(&[50], false, &[]));
    assert_eq!(f.stored(conv()), [2]);
}

#[test]
fn what_was_removed_is_remembered_by_id_so_that_a_replay_stays_gone() {
    let mut f = Fixture::new();
    f.receive_from_ana(&[1, 2, 3]);
    f.apply(clear(&[2], false, &[]));
    for (at, gone) in [(1, true), (2, true), (3, false)] {
        assert_eq!(f.deleted.is_tombstoned(&from_ana(at).id), gone, "{at}");
    }
    assert_eq!(f.deleted.cleared_up_to(&conv()), Some(2));
}

#[test]
fn one_big_chat_delete_remembers_only_its_newest() {
    let all: Vec<Message> = (1..=1_005).map(from_ana).collect();
    let ids = chat_tombstones(&all);
    assert_eq!(ids.len(), CHAT_TOMBSTONES_MAX);
    assert_eq!(ids[0], all[1_004].id);
    assert_eq!(ids[999], all[5].id);
}

fn file(id: &str, uuid: Option<&str>, digest: Option<&str>) -> Attachment {
    Attachment {
        id: id.into(),
        content_type: "image/jpeg".into(),
        client_uuid: uuid.map(Into::into),
        digest: digest.map(Into::into),
        ..Attachment::default()
    }
}

fn with_files(body: &str, attachments: Vec<Attachment>) -> Message {
    Message {
        body: body.into(),
        attachments,
        ..from_ana(1)
    }
}

fn one_file(
    uuid: Option<&str>,
    digest: Option<&str>,
    hash: Option<&str>,
    at: Millis,
) -> DeletedForMe {
    DeletedForMe {
        attachments: vec![DeletedAttachment {
            chat: conv(),
            message: key("ana", at),
            client_uuid: uuid.map(Into::into),
            digest: digest.map(Into::into),
            plaintext_hash: hash.map(Into::into),
        }],
        ..DeletedForMe::default()
    }
}

impl Fixture {
    fn files(&mut self) -> Option<Vec<String>> {
        let work = self.app.archive.run(|h| h.get(&from_ana(1).id));
        let message = self.time.block_on(work).unwrap()?;
        Some(message.attachments.into_iter().map(|a| a.id).collect())
    }

    fn files_deleted(&mut self) -> Vec<String> {
        let idle = self.cleanup.idle();
        self.time.block_on(idle);
        self.backend.take_asked()
    }
}

#[test]
fn one_attachment_goes_by_client_uuid_else_digest_and_the_message_stays() {
    for what in [
        one_file(Some("A"), None, None, 1),
        one_file(Some("nope"), Some("D1"), None, 1),
    ] {
        let mut f = Fixture::new();
        f.arrive([with_files(
            "",
            vec![
                file("a.jpg", Some("A"), Some("D1")),
                file("b.jpg", Some("B"), Some("D2")),
            ],
        )]);
        f.apply(what);
        assert_eq!(f.files().unwrap(), ["b.jpg"]);
        let id = from_ana(1).id;
        let shown = f
            .app
            .stores
            .messages
            .get()
            .message(&conv(), &id)
            .cloned()
            .unwrap();
        assert_eq!(shown.attachments.len(), 1);
        // Only the removed one is dropped, and a partial delete leaves no tombstone.
        assert_eq!(f.files_deleted(), ["delete attachments a.jpg"]);
        assert!(!f.deleted.is_deleted(&from_ana(1)));
    }
}

#[test]
fn a_name_that_fits_no_attachment_changes_nothing() {
    let mut f = Fixture::new();
    f.arrive([with_files("", vec![file("a.jpg", Some("A"), None)])]);
    f.apply(one_file(Some("other"), None, None, 1));
    f.apply(one_file(None, None, Some("only-a-hash"), 1));
    f.apply(one_file(Some("A"), None, None, 99));
    assert_eq!(f.files().unwrap(), ["a.jpg"]);
    assert!(f.files_deleted().is_empty());
}

#[test]
fn a_message_left_with_nothing_goes_and_one_with_text_stays() {
    for (body, left) in [("  ", None), ("hello", Some(Vec::new()))] {
        let mut f = Fixture::new();
        f.arrive([with_files(body, vec![file("a.jpg", Some("A"), None)])]);
        f.apply(one_file(Some("A"), None, None, 1));
        assert_eq!(f.files(), left);
        assert_eq!(f.deleted.is_deleted(&from_ana(1)), left.is_none());
        assert_eq!(f.files_deleted(), ["delete attachments a.jpg"]);
    }
}

#[test]
fn a_message_of_the_users_own_in_a_group_goes_and_only_that_group_changes() {
    let mut f = Fixture::new();
    let group = ConversationId::group("g1");
    let own = Message::new(group.clone(), "me".into(), 2);
    f.arrive([own, Message::new(group.clone(), "bo".into(), 3)]);
    f.receive_from_ana(&[1]);
    f.apply(DeletedForMe {
        messages: vec![(group.clone(), key("me", 2))],
        ..DeletedForMe::default()
    });
    assert_eq!(f.stored(group), [3]);
    assert_eq!(f.stored(conv()), [1]);
}
