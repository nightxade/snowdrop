//! Accepting, deleting, blocking and unblocking, here and as answered on the phone.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use snowdrop_core::backend::{Feature, PhoneAnswer};
use snowdrop_core::records::{MemoryRecords, Records};
use snowdrop_core::services::App;
use snowdrop_core::services::attachment_cleanup::AttachmentCleanup;
use snowdrop_core::services::deleted_messages::DeletedMessages;
use snowdrop_core::services::message_requests::{MessageRequestService, RequestHooks};
use snowdrop_core::stores::spaces::{SpaceInput, Spaces, SpacesData};
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_core::{Error, ErrorKind, Result, Store};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::message_requests::MessageRequestState::{self, Accepted, Blocked, Request};
use snowdrop_domain::{ContactId, ConversationId, Message};

const NOW: i64 = 1_790_000_000_000;
/// After everything the chats hold, so the phone's answer is the newest thing.
const AT: i64 = NOW + 60_000;

#[derive(Default)]
struct Hooks {
    held_sent: RefCell<Vec<ConversationId>>,
    deleted: RefCell<Vec<ConversationId>>,
}

impl RequestHooks for Hooks {
    fn send_held_receipts(&self, chat: ConversationId) -> LocalBoxFuture<'static, Result<()>> {
        self.held_sent.borrow_mut().push(chat);
        async { Ok(()) }.boxed_local()
    }

    fn conversation_deleted(&self, chat: &ConversationId) {
        self.deleted.borrow_mut().push(chat.clone());
    }
}

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    deleted: DeletedMessages,
    spaces: Store<Spaces>,
    hooks: Rc<Hooks>,
    service: MessageRequestService,
}

fn dm() -> ConversationId {
    ConversationId::direct(&"quist".into())
}

fn club() -> ConversationId {
    ConversationId::group("club")
}

fn me() -> ContactId {
    "me".into()
}

fn quist() -> Contact {
    Contact {
        name: "Marlowe Quist".into(),
        ..contact("quist")
    }
}

fn dm_chat() -> Conversation {
    Conversation {
        member_ids: vec![me(), "quist".into()],
        last_activity_at: NOW,
        ..common::direct("quist")
    }
}

fn club_chat() -> Conversation {
    Conversation {
        member_ids: vec![me(), "vex".into()],
        admin_ids: vec!["vex".into()],
        last_activity_at: NOW,
        ..common::group("club")
    }
}

impl Fixture {
    fn new() -> Self {
        Self::with([Feature::MessageRequests, Feature::Blocking, Feature::Groups])
    }

    fn with(features: impl IntoIterator<Item = Feature>) -> Self {
        let time = TestRuntime::starting_at(NOW);
        let backend = FakeBackend::new(contact("me"), features);
        let app = app(&time, &backend);
        app.stores.session.update(|s| s.me = Some(contact("me")));
        app.stores
            .contacts
            .update(|c| c.upsert_many([contact("me"), quist(), contact("vex")]));
        app.stores
            .conversations
            .update(|c| c.upsert_many([dm_chat(), club_chat()]));
        let records = Rc::new(MemoryRecords::default()) as Rc<dyn Records>;
        let deleted = DeletedMessages::new(records, || "demo".into(), time.runtime.clone());
        let mut made = 0;
        let spaces = Store::new(Spaces::new(
            SpacesData::default(),
            Box::new(move |kind| {
                made += 1;
                format!("{kind}-{made}")
            }),
        ));
        let hooks = Rc::new(Hooks::default());
        let service = MessageRequestService::new(
            Rc::clone(&app),
            deleted.clone(),
            AttachmentCleanup::new(Rc::clone(&app)),
            spaces.clone(),
            Rc::clone(&hooks) as Rc<dyn RequestHooks>,
        );
        let mut f = Self {
            time,
            backend,
            app,
            deleted,
            spaces,
            hooks,
            service,
        };
        for (chat, author) in [(dm(), "quist"), (club(), "vex")] {
            for sent_at in [NOW - 2, NOW - 1] {
                f.arrive(Message::new(chat.clone(), author.into(), sent_at));
            }
        }
        f
    }

    fn arrive(&mut self, message: Message) {
        let work = self
            .app
            .archive
            .run(move |h| h.upsert(message, |_, new| new));
        let stored = self.time.block_on(work).unwrap().message;
        self.app.stores.conversations.update(|c| {
            c.apply_incoming(&stored, &me());
            c.note_latest(Rc::new(stored));
        });
    }

    /// Forgets what the service remembered in memory, as a restart does.
    fn restart(&mut self) {
        self.service = MessageRequestService::new(
            Rc::clone(&self.app),
            self.deleted.clone(),
            AttachmentCleanup::new(Rc::clone(&self.app)),
            self.spaces.clone(),
            Rc::clone(&self.hooks) as Rc<dyn RequestHooks>,
        );
    }

    fn run(&mut self, work: impl Future<Output = bool> + 'static) -> bool {
        let done = self.time.block_on(work);
        self.time.settle();
        done
    }

    fn accept(&mut self, chat: &ConversationId) -> bool {
        let work = self.service.accept(chat);
        self.run(work)
    }

    fn remove(&mut self, chat: &ConversationId) -> bool {
        let work = self.service.remove(chat);
        self.run(work)
    }

    fn block(&mut self, chat: &ConversationId) -> bool {
        let work = self.service.block(chat);
        self.run(work)
    }

    fn unblock(&mut self, chat: &ConversationId) -> bool {
        let work = self.service.unblock(chat);
        self.run(work)
    }

    fn phone(&mut self, chat: ConversationId, answer: PhoneAnswer, at: i64) {
        let service = self.service.clone();
        self.time
            .block_on(async move { service.apply_synced(chat, None, answer, at).await });
        self.time.settle();
    }

    fn state(&self, chat: &ConversationId) -> MessageRequestState {
        self.app.request_state(chat)
    }

    fn history(&mut self, chat: ConversationId) -> Vec<Message> {
        let work = self
            .app
            .archive
            .run(move |h| h.page(&chat, snowdrop_history::From::Newest, 500));
        self.time.block_on(work).unwrap()
    }

    fn lines(&mut self, chat: ConversationId) -> Vec<String> {
        let all = self.history(chat);
        all.into_iter().filter_map(|m| m.system_text).collect()
    }

    fn there(&self, chat: &ConversationId) -> bool {
        self.app.stores.conversations.get().get(chat).is_some()
    }

    fn unread(&self, chat: &ConversationId) -> u32 {
        self.app.stores.conversations.get().unread(chat).count
    }

    /// The calls that told signal-cli anything.
    fn told(&self) -> Vec<String> {
        self.backend.take_asked()
    }

    fn accepted_at(&self, chat: &ConversationId) -> Option<i64> {
        self.app.stores.local.get().accepted_at(chat)
    }

    fn deleted_at(&self, chat: &ConversationId) -> Option<i64> {
        self.app.stores.local.get().deleted_at(chat)
    }

    fn blocked_contact(&self) -> bool {
        let contacts = self.app.stores.contacts.get();
        contacts.get(&"quist".into()).is_some_and(|c| c.blocked)
    }
}

fn refused() -> Error {
    Error::new(ErrorKind::Io, "")
}

const ACCEPTED_LINE: &str = "You accepted Marlowe Quist's message request";
const BLOCKED_LINE: &str = "You blocked this person";
const UNBLOCKED_LINE: &str = "You unblocked this person";
const REPORTED_LINE: &str = "Reported as spam";

#[test]
fn accept_tells_the_backend_accepts_here_notes_it_and_sends_held_receipts() {
    for (chat, line) in [
        (dm(), ACCEPTED_LINE),
        (club(), "You accepted the message request"),
    ] {
        let mut f = Fixture::new();
        assert_eq!(f.state(&chat), Request);
        assert!(f.accept(&chat));
        assert_eq!(f.told(), [format!("answer {chat} Accept")]);
        assert_eq!(f.accepted_at(&chat), Some(NOW));
        assert_eq!(f.state(&chat), Accepted);
        assert_eq!(*f.hooks.held_sent.borrow(), std::slice::from_ref(&chat));
        assert_eq!(f.lines(chat.clone()), [line]);
        assert_eq!(f.unread(&chat), 2, "a line reads nothing");
        let conversations = f.app.stores.conversations.get();
        let latest = conversations.last_message(&chat).unwrap();
        assert_eq!(latest.system_text, None, "never the preview");
    }
}

#[test]
fn a_failed_answer_changes_nothing() {
    let mut f = Fixture::new();
    f.backend.answer_request.once(Err(refused()));
    f.backend.answer_request.once(Err(refused()));
    f.backend.set_blocked.once(Err(refused()));
    assert!(!f.accept(&dm()));
    assert!(!f.remove(&dm()));
    assert!(!f.block(&club()));
    assert_eq!((f.state(&dm()), f.state(&club())), (Request, Request));
    assert_eq!(f.accepted_at(&dm()), None);
    assert!(f.there(&dm()));
    assert!(f.lines(dm()).is_empty());
    assert!(!f.told().iter().any(|c| c.starts_with("leave")));
}

#[test]
fn delete_takes_the_chat_its_messages_its_draft_and_its_place() {
    for chat in [dm(), club()] {
        let mut f = Fixture::new();
        let space = f.spaces.update(|s| {
            s.create_space(&SpaceInput {
                name: "Elsewhere",
                chats: std::slice::from_ref(&chat),
                ..SpaceInput::default()
            })
        });
        assert_eq!(
            f.spaces.get().data().space_of(&chat).map(|s| s.id.clone()),
            Some(space)
        );
        f.app
            .stores
            .local
            .update(|l| l.set_draft(&chat, "a reply never sent"));
        assert!(f.remove(&chat));
        assert_eq!(f.told(), [format!("answer {chat} Delete")]);
        assert!(!f.there(&chat));
        assert!(f.history(chat.clone()).is_empty());
        assert_eq!(f.deleted_at(&chat), Some(NOW));
        assert_eq!(f.accepted_at(&chat), None);
        assert_eq!(f.app.stores.local.get().draft(&chat), "");
        assert!(f.spaces.get().data().space_of(&chat).is_none());
        assert_eq!(*f.hooks.deleted.borrow(), std::slice::from_ref(&chat));
        let kind = chat.parts().map_or(ConversationKind::Direct, |p| p.0);
        assert!(f.spaces.get().data().is_in_home(&chat, kind));
        let gone = snowdrop_domain::MessageId::new(&"quist".into(), NOW - 1);
        assert_eq!(f.deleted.is_tombstoned(&gone), chat == dm());
    }
}

#[test]
fn a_delete_the_history_refused_is_finished_later() {
    // The chat is marked deleted and its messages are still there.
    let mut f = Fixture::new();
    f.app.stores.local.update(|l| l.mark_deleted(&dm(), NOW));
    let service = f.service.clone();
    f.time
        .block_on(async move { service.finish_deletes().await });
    assert!(f.history(dm()).is_empty());
    assert_eq!(f.history(club()).len(), 2);
    assert!(f.told().is_empty());
}

#[test]
fn block_shows_the_chat_as_blocked_and_unblock_accepts_it() {
    let mut f = Fixture::new();
    assert!(f.block(&dm()));
    assert_eq!(f.told(), [format!("blocked {} true", dm())]);
    assert_eq!(f.state(&dm()), Blocked);
    assert!(f.there(&dm()));
    assert!(f.unblock(&dm()));
    assert_eq!(f.told(), [format!("blocked {} false", dm())]);
    assert_eq!(f.state(&dm()), Accepted);
    assert_eq!(*f.hooks.held_sent.borrow(), [dm()]);
}

#[test]
fn a_blocked_direct_chat_is_left_with_nothing_unread_and_nobody_told_of_reading() {
    for on_the_phone in [false, true] {
        let mut f = Fixture::new();
        f.app
            .stores
            .local
            .update(|l| l.set_marked_unread(&dm(), true));
        assert_eq!(f.unread(&dm()), 2);
        if on_the_phone {
            f.phone(dm(), PhoneAnswer::Block, AT);
        } else {
            f.block(&dm());
        }
        assert_eq!(f.unread(&dm()), 0);
        let local = f.app.stores.local.get();
        assert!(!local.conversation(&dm()).is_some_and(|c| c.marked_unread));
        assert!(!f.told().iter().any(|c| c.starts_with("read")));
        let cursors = f
            .time
            .block_on(f.app.archive.run(snowdrop_history::History::read_cursors));
        assert!(cursors.unwrap().contains_key(&dm()));
    }
}

#[test]
fn blocking_or_unblocking_twice_adds_no_second_line() {
    let mut f = Fixture::new();
    let second = Duration::from_secs(1);
    f.block(&dm());
    f.time.advance(second);
    f.block(&dm());
    assert_eq!(f.lines(dm()), [BLOCKED_LINE]);
    f.time.advance(second);
    f.unblock(&dm());
    f.time.advance(second);
    f.unblock(&dm());
    assert_eq!(f.lines(dm()), [BLOCKED_LINE, UNBLOCKED_LINE]);

    let mut f = Fixture::new();
    f.phone(dm(), PhoneAnswer::Block, AT);
    f.block(&dm());
    assert_eq!(f.lines(dm()), [BLOCKED_LINE]);
}

#[test]
fn blocking_a_group_leaves_it_and_keeps_its_messages() {
    let mut f = Fixture::new();
    f.app
        .stores
        .local
        .update(|l| l.set_draft(&club(), "unsent"));
    assert!(f.block(&club()));
    assert_eq!(
        f.told(),
        [
            format!("blocked {} true", club()),
            format!("leave {} ", club())
        ]
    );
    {
        let conversations = f.app.stores.conversations.get();
        let group = conversations.get(&club()).unwrap();
        assert!(group.blocked && group.left);
        assert!(!group.member_ids.contains(&me()));
    }
    assert_eq!(f.app.stores.local.get().draft(&club()), "");
    assert_eq!(f.history(club()).len(), 3);
    assert!(f.unblock(&club()));
    assert!(f.app.stores.conversations.get().get(&club()).unwrap().left);
    assert!(
        !f.app
            .stores
            .conversations
            .get()
            .get(&club())
            .unwrap()
            .blocked
    );
}

#[test]
fn a_group_whose_only_admin_is_the_user_is_blocked_and_not_left() {
    let mut f = Fixture::new();
    let sole = Conversation {
        admin_ids: vec![me()],
        ..club_chat()
    };
    f.app.stores.conversations.update(|c| c.upsert(sole));
    assert!(f.block(&club()));
    assert!(!f.told().iter().any(|c| c.starts_with("leave")));
    assert_eq!(f.state(&club()), Blocked);
}

#[test]
fn a_person_with_no_chat_can_be_unblocked() {
    let mut f = Fixture::new();
    f.app.stores.contacts.update(|c| {
        c.upsert(Contact {
            blocked: true,
            ..contact("stranger")
        });
    });
    let chat = ConversationId::direct(&"stranger".into());
    assert!(f.service.can_block());
    assert!(f.unblock(&chat));
    let contacts = f.app.stores.contacts.get();
    assert!(!contacts.get(&"stranger".into()).unwrap().blocked);
}

#[test]
fn an_answer_about_nothing_known_is_refused() {
    let mut f = Fixture::new();
    let nobody = ConversationId::direct(&"nobody".into());
    assert!(!f.accept(&nobody));
    assert!(!f.remove(&nobody));
    assert!(!f.block(&nobody));
    assert!(!f.unblock(&nobody));
    assert!(f.told().is_empty());
}

#[test]
fn without_the_features_the_answer_is_only_local() {
    let mut f = Fixture::with([]);
    assert!(!f.service.can_block());
    assert!(f.accept(&dm()));
    assert_eq!(f.state(&dm()), Accepted);
    assert!(f.block(&dm()));
    assert!(f.told().is_empty());
}

#[test]
fn a_second_accept_joins_the_one_in_flight() {
    let mut f = Fixture::new();
    let answer = f.backend.answer_request.held();
    let (first, second) = (f.service.accept(&dm()), f.service.accept(&dm()));
    f.time.settle();
    answer.send(Ok(())).unwrap();
    assert!(f.run(first));
    assert!(f.run(second));
    assert_eq!(f.told().len(), 1);
    // Once it is done, the next one is a new answer.
    assert!(f.accept(&dm()));
    assert_eq!(f.told().len(), 1);
}

#[test]
fn answers_to_one_chat_run_in_the_order_given_and_the_last_wins() {
    let mut f = Fixture::new();
    let answer = f.backend.answer_request.held();
    let accept = f.service.accept(&dm());
    let block = f.service.block(&dm());
    let again = f.service.accept(&dm());
    f.time.settle();
    assert_eq!(f.told().len(), 1, "the block waits");
    answer.send(Ok(())).unwrap();
    assert!(f.run(accept));
    assert!(f.run(block));
    assert!(f.run(again));
    let told = f.told();
    assert_eq!(told[0], format!("blocked {} true", dm()));
    assert_eq!(told[1], format!("answer {} Accept", dm()), "not joined");
    assert!(f.blocked_contact());
}

#[test]
fn the_phones_accept_is_as_one_made_here_and_nothing_is_sent() {
    for (chat, line) in [
        (dm(), ACCEPTED_LINE),
        (club(), "You accepted the message request"),
    ] {
        let mut f = Fixture::new();
        f.phone(chat.clone(), PhoneAnswer::Accept, AT);
        assert_eq!(f.state(&chat), Accepted);
        assert_eq!(f.accepted_at(&chat), Some(AT));
        let all = f.history(chat.clone());
        let written = all.last().unwrap();
        assert_eq!(written.system_text.as_deref(), Some(line));
        assert!(written.previewless);
        assert_eq!(written.sent_at, AT);
        assert!(f.told().is_empty());
        assert!(f.hooks.held_sent.borrow().is_empty());
    }
}

/// The answers in turn; then the state, whether the chat is there, whether the person is left
/// blocked, and the lines.
type Answered = (
    &'static [PhoneAnswer],
    MessageRequestState,
    bool,
    bool,
    &'static [&'static str],
);

#[test]
fn the_phones_other_answers_apply_without_telling_anyone() {
    use PhoneAnswer::{Block, BlockAndDelete, BlockAndSpam, Delete, Spam, UnblockAndAccept};
    let cases: [Answered; 6] = [
        (&[Block], Blocked, true, true, &[BLOCKED_LINE]),
        (
            &[Block, UnblockAndAccept],
            Accepted,
            true,
            false,
            &[BLOCKED_LINE, UNBLOCKED_LINE],
        ),
        (&[Spam], Request, true, false, &[REPORTED_LINE]),
        (
            &[BlockAndSpam],
            Blocked,
            true,
            true,
            &[BLOCKED_LINE, REPORTED_LINE],
        ),
        (&[Delete], Request, false, false, &[]),
        (&[BlockAndDelete], Blocked, false, true, &[]),
    ];
    for (answers, state, there, blocked, lines) in cases {
        let mut f = Fixture::new();
        for (step, answer) in (0..).zip(answers) {
            f.phone(dm(), *answer, AT + step);
        }
        assert_eq!(f.there(&dm()), there, "{answers:?}");
        if there {
            assert_eq!(f.state(&dm()), state, "{answers:?}");
        } else {
            assert!(f.history(dm()).is_empty(), "{answers:?}");
            assert_eq!(f.deleted_at(&dm()), Some(AT));
        }
        assert_eq!(f.blocked_contact(), blocked, "{answers:?}");
        assert_eq!(f.lines(dm()), lines, "{answers:?}");
        assert!(f.told().is_empty(), "{answers:?}");
    }
}

#[test]
fn the_phones_block_of_a_group_does_not_leave_it() {
    let mut f = Fixture::new();
    f.phone(club(), PhoneAnswer::Block, AT);
    {
        let conversations = f.app.stores.conversations.get();
        let group = conversations.get(&club()).unwrap();
        assert!(group.blocked && !group.left);
    }
    assert_eq!(f.lines(club()), ["You blocked the group"]);
    assert!(f.told().is_empty());
}

#[test]
fn a_delete_older_than_what_is_in_the_chat_keeps_it() {
    let mut f = Fixture::new();
    f.phone(dm(), PhoneAnswer::Delete, 1);
    assert!(f.there(&dm()));
    assert_eq!(f.history(dm()).len(), 2);
}

#[test]
fn a_replayed_answer_changes_nothing_and_writes_no_second_line() {
    use PhoneAnswer::{Accept, Block, BlockAndSpam, Spam};
    for answer in [Accept, Block, Spam, BlockAndSpam] {
        let mut f = Fixture::new();
        f.phone(dm(), answer, AT);
        let (lines, state) = (f.lines(dm()), f.state(&dm()));
        assert!(!lines.is_empty());
        for restart in [false, true] {
            if restart {
                f.restart();
            }
            f.phone(dm(), answer, AT);
            assert_eq!((f.lines(dm()), f.state(&dm())), (lines.clone(), state));
        }
    }
}

#[test]
fn a_report_is_written_once_however_it_is_told() {
    let mut f = Fixture::new();
    f.phone(dm(), PhoneAnswer::Spam, AT);
    f.phone(dm(), PhoneAnswer::BlockAndSpam, AT);
    f.restart();
    f.phone(dm(), PhoneAnswer::Spam, AT);
    let reports = f.lines(dm());
    assert_eq!(reports.iter().filter(|l| *l == REPORTED_LINE).count(), 1);
}

#[test]
fn a_replay_cannot_undo_what_came_after_it() {
    use PhoneAnswer::{Accept, Block, UnblockAndAccept};
    let mut f = Fixture::new();
    f.phone(dm(), Accept, AT);
    f.phone(dm(), Block, AT + 5);
    f.phone(dm(), Accept, AT);
    assert_eq!(f.state(&dm()), Blocked);

    let mut f = Fixture::new();
    f.phone(dm(), Block, AT);
    f.phone(dm(), UnblockAndAccept, AT + 5);
    f.restart();
    f.phone(dm(), Block, AT);
    assert_eq!(f.state(&dm()), Accepted);
}

/// The phone's answer, then the user acts here a while later, then a restart and the replay.
fn replayed_after(first: PhoneAnswer, then: impl FnOnce(&mut Fixture)) -> Fixture {
    let mut f = Fixture::new();
    f.phone(dm(), first, AT);
    f.time.advance(Duration::from_secs(120));
    then(&mut f);
    f.restart();
    f.phone(dm(), first, AT);
    f
}

#[test]
fn a_replay_after_a_restart_leaves_what_was_done_here_since() {
    let f = replayed_after(PhoneAnswer::Accept, |f| {
        f.remove(&dm());
    });
    assert!(f.deleted_at(&dm()).is_some());
    assert_eq!(f.accepted_at(&dm()), None);
    assert!(!f.there(&dm()));

    let f = replayed_after(PhoneAnswer::Accept, |f| {
        f.block(&dm());
    });
    assert_eq!(f.state(&dm()), Blocked);

    let f = replayed_after(PhoneAnswer::Block, |f| {
        f.unblock(&dm());
    });
    assert_eq!(f.state(&dm()), Accepted);

    let f = replayed_after(PhoneAnswer::UnblockAndAccept, |f| {
        f.block(&dm());
    });
    assert_eq!(f.state(&dm()), Blocked);
}

#[test]
fn an_old_delete_leaves_a_chat_accepted_here_since() {
    for answer in [PhoneAnswer::Delete, PhoneAnswer::BlockAndDelete] {
        let mut f = Fixture::new();
        f.accept(&dm());
        f.restart();
        f.phone(dm(), answer, NOW);
        assert!(f.there(&dm()), "{answer:?}");
        assert_eq!(f.state(&dm()), Accepted);
        assert_eq!(f.history(dm()).len(), 3);
    }
}

#[test]
fn a_delete_replayed_does_nothing_more() {
    let mut f = Fixture::new();
    f.phone(dm(), PhoneAnswer::Delete, AT);
    f.restart();
    f.phone(dm(), PhoneAnswer::Delete, AT);
    assert_eq!(f.deleted_at(&dm()), Some(AT));
    assert_eq!(f.hooks.deleted.borrow().len(), 1);
}

#[test]
fn an_answer_finds_the_chat_under_the_number_when_the_id_is_unknown() {
    let mut f = Fixture::new();
    let unknown = ConversationId::direct(&"nobody-here".into());
    f.phone(unknown.clone(), PhoneAnswer::Spam, AT);
    assert!(f.lines(dm()).is_empty());
    let service = f.service.clone();
    f.time.block_on(async move {
        service
            .apply_synced(unknown, Some(dm()), PhoneAnswer::Spam, AT)
            .await;
    });
    assert_eq!(f.lines(dm()), [REPORTED_LINE]);
}

#[test]
fn a_block_stamped_after_an_own_message_processed_late_still_applies() {
    use snowdrop_core::stores::message_requests::accept_for_outgoing;
    let mut f = Fixture::new();
    f.time.advance(Duration::from_secs(600));
    let own: Vec<Message> = [AT - 19_995, AT - 20_000]
        .map(|at| Message::new(dm(), me(), at))
        .into();
    f.app
        .stores
        .local
        .update(|l| accept_for_outgoing(l, Some(&me()), &own));
    assert_eq!(f.accepted_at(&dm()), Some(AT - 20_000));
    f.phone(dm(), PhoneAnswer::Block, AT);
    assert_eq!(f.state(&dm()), Blocked);
    assert_eq!(f.lines(dm()), [BLOCKED_LINE]);
}
