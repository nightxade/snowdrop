//! Unread counts, receipts and countdowns as chats are read, here and on other devices.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use snowdrop_core::backend::{
    Feature, MessageRef, PartialFailure, PhonePrivacy, ReadSummary, ReceiptOutcome, SyncOutcome,
};
use snowdrop_core::services::App;
use snowdrop_core::services::read_state::ReadState;
use snowdrop_core::stores::privacy::PhonePrivacyState::{Pending, Ready};
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_core::{Error, ErrorKind, Result};
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId, Seq};
use snowdrop_history::Batch;

const NOW: Millis = 1_000_000;

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    reads: ReadState,
    expiries: Rc<RefCell<Vec<Millis>>>,
}

fn ana() -> ConversationId {
    ConversationId::direct(&"ana".into())
}

fn bo() -> ConversationId {
    ConversationId::direct(&"bo".into())
}

fn lost() -> Error {
    Error::new(ErrorKind::ConnectionLost, "to +15550100")
}

fn refs(author: &str, sent_ats: &[Millis]) -> Vec<MessageRef> {
    let name = |at: &Millis| MessageRef {
        author: author.into(),
        sent_at: *at,
    };
    sent_ats.iter().map(name).collect()
}

impl Fixture {
    /// Two accepted chats, with Ana and with Bo.
    fn new() -> Self {
        let time = TestRuntime::starting_at(NOW);
        let backend = FakeBackend::new(contact("me"), [Feature::ReadSync]);
        let app = app(&time, &backend);
        app.stores.session.update(|s| s.me = Some(contact("me")));
        for (chat, peer) in [(ana(), "ana"), (bo(), "bo")] {
            app.stores.contacts.update(|c| c.upsert(contact(peer)));
            let conversation = Conversation::direct(&"me".into(), &peer.into(), peer);
            app.stores.conversations.update(|c| c.upsert(conversation));
            app.stores.local.update(|l| l.mark_accepted(&chat, NOW));
        }
        let expiries = Rc::new(RefCell::new(Vec::new()));
        let into = Rc::clone(&expiries);
        let reads = ReadState::new(Rc::clone(&app), move |at| into.borrow_mut().push(at));
        Self {
            time,
            backend,
            app,
            reads,
            expiries,
        }
    }

    /// Stores a message in the chat with `chat`'s peer and counts it, as the sync service does.
    fn arrive(
        &mut self,
        chat: &ConversationId,
        author: &str,
        sent_at: Millis,
        edit: impl FnOnce(&mut Message),
    ) -> Message {
        let mut message = Message::new(chat.clone(), ContactId::from(author), sent_at);
        edit(&mut message);
        let store = self
            .app
            .archive
            .run(move |h| h.upsert(message, |_, new| new));
        let stored = self.time.block_on(store).unwrap().message;
        self.reads.note_arrival(&stored);
        let me = ContactId::from("me");
        self.app
            .stores
            .conversations
            .update(|c| c.apply_incoming(&stored, &me));
        stored
    }

    fn ana_writes(&mut self, sent_at: Millis) -> Message {
        self.arrive(&ana(), "ana", sent_at, |_| ())
    }

    fn run<T: 'static, F: Future<Output = Result<T>> + 'static>(
        &mut self,
        work: impl FnOnce(ReadState) -> F,
    ) -> T {
        let work = work(self.reads.clone());
        self.time.block_on(work).unwrap()
    }

    /// Reads a chat and waits for its receipts; answers with the calls made for it.
    fn read(&mut self, chat: &ConversationId) -> Vec<String> {
        let chat = chat.clone();
        self.run(|reads| async move {
            reads.mark_read(&chat).await?.settled().await;
            Ok(())
        });
        self.time.settle();
        self.backend.take_asked()
    }

    fn unread(&self, chat: &ConversationId) -> u32 {
        self.app.stores.conversations.get().unread(chat).count
    }

    fn cursor(&mut self, chat: &ConversationId) -> Option<Seq> {
        let shown = self.app.stores.conversations.get().read_cursor(chat);
        let stored = self
            .app
            .archive
            .run(snowdrop_history::History::read_cursors);
        assert_eq!(
            self.time.block_on(stored).unwrap().get(chat).copied(),
            shown
        );
        shown
    }

    fn stored(&mut self, id: &MessageId) -> Message {
        let id = id.clone();
        let get = self.app.archive.run(move |h| h.get(&id));
        self.time.block_on(get).unwrap().unwrap()
    }
}

fn lasts(ms: Millis) -> impl FnOnce(&mut Message) {
    move |m| m.expires_after_read_ms = Some(ms)
}

#[test]
fn reading_a_chat_tells_about_exactly_what_was_unread() {
    let mut f = Fixture::new();
    f.ana_writes(1);
    assert_eq!(f.read(&ana()), ["read receipt dm:ana ana:1"]);
    f.ana_writes(2);
    f.arrive(&ana(), "me", 3, |_| ());
    let last = f.ana_writes(4);
    assert_eq!(f.unread(&ana()), 2);
    assert_eq!(f.read(&ana()), ["read receipt dm:ana ana:2,ana:4"]);
    assert_eq!(f.unread(&ana()), 0);
    assert_eq!(f.cursor(&ana()), last.seq);
    assert!(f.read(&ana()).is_empty());
}

#[test]
fn reading_ends_the_mark_the_user_set_and_tells_nobody_of_it() {
    let mut f = Fixture::new();
    f.app
        .stores
        .local
        .update(|l| l.set_marked_unread(&ana(), true));
    assert!(f.read(&ana()).is_empty());
    let local = f.app.stores.local.get();
    assert!(local.conversation(&ana()).is_none_or(|c| !c.marked_unread));
}

#[test]
fn without_a_receipt_only_the_own_devices_are_told_if_that_can_be_done() {
    for (sync, expected) in [(true, vec!["read sync dm:ana ana:1"]), (false, vec![])] {
        let mut f = Fixture::new();
        if !sync {
            f.backend.features.take();
        }
        f.app
            .stores
            .settings
            .update(|s| s.behaviour.send_read_receipts = false);
        f.ana_writes(1);
        assert_eq!(f.read(&ana()), expected);
    }
}

#[test]
fn the_sender_of_a_request_hears_of_it_only_once_it_is_accepted() {
    let mut f = Fixture::new();
    let cyd = ConversationId::direct(&"cyd".into());
    f.app.stores.contacts.update(|c| c.upsert(contact("cyd")));
    let request = Conversation::direct(&"me".into(), &"cyd".into(), "Cyd");
    f.app.stores.conversations.update(|c| c.upsert(request));
    f.arrive(&cyd, "cyd", 1, |_| ());
    assert_eq!(f.read(&cyd), ["read sync dm:cyd cyd:1"]);
    f.arrive(&cyd, "cyd", 2, |_| ());
    f.app.stores.local.update(|l| l.mark_accepted(&cyd, NOW));
    let chat = cyd.clone();
    f.run(|reads| async move { reads.send_held_back(&chat).await });
    f.time.settle();
    // The unread one is not told of.
    assert_eq!(f.backend.take_asked(), ["read receipt dm:cyd cyd:1"]);
}

#[test]
fn accepting_repeats_no_sync_but_one_that_never_went_out_is_kept() {
    let mut f = Fixture::new();
    let receipts = |f: &Fixture, on| {
        let settings = &f.app.stores.settings;
        settings.update(|s| s.behaviour.send_read_receipts = on);
    };
    let accept = |f: &mut Fixture| {
        f.run(|reads| async move { reads.send_held_back(&ana()).await });
        f.time.settle();
        f.backend.take_asked()
    };
    receipts(&f, false);
    f.ana_writes(1);
    f.read(&ana());
    assert!(accept(&mut f).is_empty());

    receipts(&f, true);
    f.backend.mark_read.once(Err(lost()));
    f.backend.mark_read.once(Err(lost()));
    f.ana_writes(2);
    f.read(&ana());
    assert_eq!(accept(&mut f), ["read receipt dm:ana ana:1,ana:2"]);
    receipts(&f, false);
    f.reads.send_failed_again();
    f.time.settle();
    assert_eq!(f.backend.take_asked(), ["read sync dm:ana ana:1,ana:2"]);
}

#[test]
fn nothing_goes_out_while_the_phones_settings_are_unknown() {
    for (receipts, blocked, expected) in [
        (true, false, "read receipt dm:ana ana:1"),
        (false, false, "read sync dm:ana ana:1"),
        (true, true, "read sync dm:ana ana:1"),
    ] {
        let mut f = Fixture::new();
        f.app.stores.session.update(|s| s.phone_privacy = Pending);
        f.ana_writes(1);
        assert!(f.read(&ana()).is_empty());
        if blocked {
            let mut peer = contact("ana");
            peer.blocked = true;
            f.app.stores.contacts.update(|c| c.upsert(peer));
        }
        let values = PhonePrivacy {
            read_receipts: Some(receipts),
            ..PhonePrivacy::default()
        };
        f.app
            .stores
            .session
            .update(|s| s.phone_privacy = Ready(values));
        f.time.settle();
        assert_eq!(f.backend.take_asked(), [expected]);
    }
}

#[test]
fn a_read_that_failed_goes_out_once_the_connection_is_back_and_only_once() {
    let mut f = Fixture::new();
    f.backend.mark_read.once(Err(lost()));
    f.ana_writes(1);
    f.read(&ana());
    f.reads.send_failed_again();
    f.reads.send_failed_again();
    f.time.settle();
    assert_eq!(f.backend.take_asked(), ["read receipt dm:ana ana:1"]);
}

#[test]
fn failed_reads_of_a_chat_go_together_with_its_next_one() {
    let mut f = Fixture::new();
    f.backend.mark_read.once(Err(lost()));
    f.backend.mark_read.once(Err(lost()));
    for (sent_at, told) in [(1, "ana:1"), (2, "ana:1,ana:2"), (3, "ana:1,ana:2,ana:3")] {
        f.ana_writes(sent_at);
        assert_eq!(f.read(&ana()), [format!("read receipt dm:ana {told}")]);
    }
    f.reads.send_failed_again();
    f.time.settle();
    assert!(f.backend.take_asked().is_empty());
}

#[test]
fn a_read_that_gets_through_takes_the_failed_ones_of_other_chats_along() {
    let mut f = Fixture::new();
    f.backend.mark_read.once(Err(lost()));
    f.ana_writes(1);
    f.read(&ana());
    f.arrive(&bo(), "bo", 2, |_| ());
    assert_eq!(
        f.read(&bo()),
        ["read receipt dm:bo bo:2", "read receipt dm:ana ana:1"]
    );
}

#[test]
fn some_recipients_failing_is_not_tried_again() {
    let mut f = Fixture::new();
    f.backend.mark_read.once(Ok(Some(ReadSummary {
        receipt: ReceiptOutcome::Success,
        sync: SyncOutcome::Success,
        failure: Some(PartialFailure {
            first: lost(),
            failed: 1,
            of: 2,
        }),
    })));
    f.ana_writes(1);
    f.read(&ana());
    f.reads.send_failed_again();
    f.time.settle();
    assert!(f.backend.take_asked().is_empty());
}

#[test]
fn a_stop_waits_briefly_for_a_receipt_and_forgets_the_rest() {
    let mut f = Fixture::new();
    let never = f.backend.mark_read.held();
    f.ana_writes(1);
    let chat = ana();
    f.run(|reads| async move { reads.mark_read(&chat).await });
    let reads = f.reads.clone();
    f.time
        .block_on(async move { reads.finish_receipts().await });
    assert_eq!(f.time.runtime.now(), NOW + 2_000);
    f.reads.stop();
    f.time.settle();
    assert!(never.is_canceled());
    f.reads.send_failed_again();
    f.time.settle();
    assert_eq!(f.backend.take_asked().len(), 1);
}

#[test]
fn what_arrives_while_a_chat_is_being_read_stays_unread() {
    let mut f = Fixture::new();
    f.ana_writes(1);
    let (reads, chat) = (f.reads.clone(), ana());
    let read = async move { drop(reads.mark_read(&chat).await) };
    f.time.runtime.spawn(read).detach();
    // The list of unread messages is taken as the task first runs; the badge comes off after.
    let me = ContactId::from("me");
    let mut late = Message::new(ana(), "ana".into(), 2);
    late.seq = Some(Seq::from(2));
    f.app
        .stores
        .conversations
        .update(|c| c.apply_incoming(&late, &me));
    f.time.settle();
    assert_eq!(f.unread(&ana()), 1);
}

#[test]
fn a_message_of_our_own_moves_the_read_position_and_starts_countdowns_from_then() {
    let mut f = Fixture::new();
    let first = f.arrive(&ana(), "ana", 1, lasts(5_000));
    let own = f.arrive(&ana(), "me", NOW - 100, |_| ());
    let later = f.arrive(&ana(), "ana", 3, lasts(5_000));
    f.run({
        let own = own.clone();
        |reads| async move { reads.note_own_message(&own).await }
    });
    assert_eq!(f.cursor(&ana()), own.seq);
    assert_eq!(f.stored(&first.id).expires_at, Some(NOW - 100 + 5_000));
    assert_eq!(f.stored(&first.id).expires_after_read_ms, None);
    assert_eq!(f.stored(&later.id).expires_at, None);
    assert_eq!(f.expiries.take(), [NOW + 4_900]);
    // The later one still starts when it is read.
    f.read(&ana());
    assert_eq!(f.expiries.take(), [NOW + 5_000]);
}

#[test]
fn a_read_on_another_device_moves_forward_only_and_counts_again() {
    let mut f = Fixture::new();
    let first = f.arrive(&ana(), "ana", 1, lasts(60));
    let second = f.ana_writes(2);
    f.ana_writes(3);
    // From the future: it counts from now.
    f.run(|r| async move {
        r.read_elsewhere(&refs("ana", &[1, 2]), Some(NOW + 9_999))
            .await
    });
    assert_eq!((f.cursor(&ana()), f.unread(&ana())), (second.seq, 1));
    assert_eq!(f.stored(&first.id).expires_at, Some(NOW + 60));
    f.run(|r| async move { r.read_elsewhere(&refs("ana", &[1]), None).await });
    assert_eq!(f.cursor(&ana()), second.seq);
    assert!(f.backend.take_asked().is_empty());
}

#[test]
fn a_read_that_beats_its_message_is_applied_when_it_comes_and_once() {
    let mut f = Fixture::new();
    f.run(|r| async move { r.read_elsewhere(&refs("ana", &[1]), None).await });
    let message = f.ana_writes(1);
    assert!(f.reads.was_read_elsewhere(&message));
    f.run({
        let message = message.clone();
        |r| async move { r.claim_read(&message).await }
    });
    assert_eq!((f.cursor(&ana()), f.unread(&ana())), (message.seq, 0));
    assert!(!f.reads.was_read_elsewhere(&message));
    let next = f.ana_writes(2);
    assert!(!f.reads.was_read_elsewhere(&next));
    assert_eq!(f.unread(&ana()), 1);
}

#[test]
fn reactions_seen_are_synced_and_stay_noted_until_that_worked() {
    let mut f = Fixture::new();
    let noted = |f: &Fixture| f.app.stores.local.get().has_unread_activity(&ana());
    f.app
        .stores
        .local
        .update(|l| l.note_unread_activity(&ana(), 7));
    f.backend.mark_read.once(Err(lost()));
    f.backend.mark_read.once(Ok(Some(ReadSummary {
        receipt: ReceiptOutcome::NoneSent,
        sync: SyncOutcome::Failed("NETWORK_FAILURE".into()),
        failure: None,
    })));
    for left in [true, true, false] {
        assert_eq!(f.read(&ana()), ["read sync dm:ana me:7"]);
        assert_eq!(noted(&f), left);
    }
    // Seen on the phone, or not to be told at all: noted no more.
    f.app
        .stores
        .local
        .update(|l| l.note_unread_activity(&ana(), 8));
    f.run(|r| async move { r.read_elsewhere(&refs("me", &[8]), None).await });
    assert!(!noted(&f));
    f.backend.features.take();
    f.app
        .stores
        .local
        .update(|l| l.note_unread_activity(&ana(), 9));
    assert!(f.read(&ana()).is_empty());
    assert!(!noted(&f));
}

#[test]
fn placed_history_is_read_as_the_phone_says_and_not_as_its_place_says() {
    // Read up to 2 or to 9; the phone brings 3 to 5, of which it had not read these.
    for (read_to, unread_there, left) in [(9, vec![4, 5], vec![4, 5, 9]), (2, vec![], vec![9])] {
        let mut f = Fixture::new();
        let mut seq_of = [1, 2, 9]
            .map(|at| (at, f.ana_writes(at).seq.unwrap()))
            .into_iter();
        let cursor = seq_of.find(|(at, _)| *at == read_to).unwrap().1;
        f.app
            .stores
            .conversations
            .update(|c| c.set_read_cursors([(ana(), cursor)]));
        let gap: Vec<_> = [3, 4, 5]
            .into_iter()
            .map(|at| Message {
                phone_unread: unread_there.contains(&at),
                ..Message::new(ana(), "ana".into(), at)
            })
            .collect();
        let store = f.app.archive.run({
            let gap = gap.clone();
            move |h| h.upsert_many(gap, Batch::Placed, |held, _| held)
        });
        let mut placed = f.time.block_on(store).unwrap().placed;
        for (message, from_phone) in placed.iter_mut().zip(&gap) {
            message.phone_unread = from_phone.phone_unread;
        }
        f.run(|r| async move { r.settle_placed(&ana(), &placed).await });
        assert_eq!(f.unread(&ana()) as usize, left.len());
        let from = f
            .app
            .stores
            .conversations
            .get()
            .read_cursor(&ana())
            .unwrap();
        let list = f.app.archive.run(move |h| h.list_after(&ana(), from));
        let after: Vec<_> = f
            .time
            .block_on(list)
            .unwrap()
            .iter()
            .map(|m| m.sent_at)
            .collect();
        assert_eq!(after, left);
    }
}

#[test]
fn reads_of_unknown_messages_are_kept_for_a_day_and_not_without_bound() {
    let mut f = Fixture::new();
    let known = |f: &Fixture, author: &str, at| {
        f.reads
            .was_read_elsewhere(&Message::new(ana(), author.into(), at))
    };
    f.run(|r| async move {
        r.read_elsewhere(&refs("bo", &[1]), None).await?;
        r.read_elsewhere(&refs("ana", &(0..501).collect::<Vec<_>>()), None)
            .await
    });
    assert!(known(&f, "bo", 1));
    assert!(!known(&f, "ana", 0) && known(&f, "ana", 1) && known(&f, "ana", 500));
    f.time.advance(Duration::from_secs(24 * 3_600 + 1));
    let message = f.ana_writes(1);
    f.run(|r| async move { r.claim_read(&message).await });
    assert_eq!(f.unread(&ana()), 1);
}
