//! What arrives about messages ends up stored, shown and told, once, in whatever order it comes.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use snowdrop_core::Result;
use snowdrop_core::backend::{Edited, Event, Feature, IdentityTrust, MessageRef, ReceiptKind};
use snowdrop_core::services::App;
use snowdrop_core::services::directory::Directory;
use snowdrop_core::services::early::Early;
use snowdrop_core::services::expiry::{Expiry, ExpiryHost};
use snowdrop_core::services::inbox::{Activity, Inbox, InboxHost, News};
use snowdrop_core::services::read_state::ReadState;
use snowdrop_core::stores::identities::KnownTrust;
use snowdrop_core::stores::ui::Place;
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::{ConversationKind, Millis};
use snowdrop_domain::message::{
    MessageKind, MessageStatus, PollContent, PollVote, Reaction, ReceiptStatus, SystemAction,
};
use snowdrop_domain::time::{DAY, HOUR};
use snowdrop_domain::{ConversationId, Message, MessageId, Seq};

const NOW: Millis = 1_000_000_000;

#[derive(Default)]
struct Log {
    news: RefCell<Vec<String>>,
    /// The messages of the activity told, as they stood.
    told: RefCell<Vec<Rc<Message>>>,
    released: RefCell<Vec<MessageId>>,
    deleted: RefCell<HashSet<MessageId>>,
    cleared: Cell<Option<Millis>>,
    handled: Cell<usize>,
}

struct Host(Rc<Log>);

impl InboxHost for Host {
    fn was_deleted(&self, message: &MessageId) -> bool {
        self.0.deleted.borrow().contains(message)
    }

    fn cleared_up_to(&self, _: &ConversationId) -> Option<Millis> {
        self.0.cleared.get()
    }

    fn release_attachments(&self, message: &Message) {
        self.0.released.borrow_mut().push(message.id.clone());
    }

    fn message_handled(&self) {
        self.0.handled.set(self.0.handled.get() + 1);
    }

    fn news(&self, news: News) {
        let line = match news {
            News::Message { message, live, .. } => format!("message {} {live}", message.id),
            News::Removed(message) => format!("removed {}", message.id),
            News::Activity {
                what,
                message,
                who,
                live,
                ..
            } => {
                let what = match what {
                    Activity::Reacted { emoji, .. } => format!("+{emoji}"),
                    Activity::ReactionTakenBack { emoji, .. } => format!("-{emoji}"),
                    Activity::Voted => "voted".into(),
                    Activity::PollEnded => "ended".into(),
                };
                let line = format!("{who} {what} {} {live}", message.id);
                self.0.told.borrow_mut().push(message);
                line
            }
        };
        self.0.news.borrow_mut().push(line);
    }
}

struct NoPurges;

impl ExpiryHost for NoPurges {
    fn queue(&self, _: LocalBoxFuture<'static, Result<()>>) {}
    fn expired(&self, _: &[MessageId]) {}
    fn removed(&self, _: &[Message]) {}
}

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    early: Rc<Early>,
    expiry: Expiry,
    inbox: Inbox,
    log: Rc<Log>,
}

fn chat() -> ConversationId {
    ConversationId::group("walks")
}

fn other_chat() -> ConversationId {
    ConversationId::group("books")
}

fn to(author: &str, sent_at: Millis) -> MessageRef {
    MessageRef {
        author: author.into(),
        sent_at,
    }
}

fn id(author: &str, sent_at: Millis) -> MessageId {
    to(author, sent_at).id()
}

fn message(author: &str, sent_at: Millis) -> Message {
    let ours = author == "me";
    Message {
        body: "hello".into(),
        status: if ours {
            MessageStatus::Sent
        } else {
            MessageStatus::Read
        },
        ..Message::new(chat(), author.into(), sent_at)
    }
}

fn poll(author: &str, sent_at: Millis, allow_multiple: bool) -> Message {
    let poll = PollContent {
        question: "Where to eat?".into(),
        options: ["Pizza", "Ramen", "Tacos"].map(String::from).to_vec(),
        allow_multiple,
        ended: false,
        ended_at: None,
        votes: Vec::new(),
    };
    Message {
        poll: Some(poll),
        ..message(author, sent_at)
    }
}

fn vote(target: MessageRef, who: &str, choice: &[usize], count: u32, at: Millis) -> Event {
    Event::PollVote {
        chat: chat(),
        target,
        vote: PollVote {
            voter_id: who.into(),
            option_indexes: choice.to_vec(),
            vote_count: count,
            at,
        },
        server_at: None,
    }
}

fn end(author: &str, sent_at: Millis, at: Millis) -> Event {
    Event::PollEnded {
        chat: chat(),
        target: to(author, sent_at),
        at,
        server_at: None,
    }
}

fn reaction(target: MessageRef, who: &str, emoji: &str, remove: bool) -> Event {
    Event::Reaction {
        chat: chat(),
        target,
        reaction: Reaction {
            emoji: emoji.into(),
            author_id: who.into(),
            at: NOW + 50,
        },
        remove,
        server_at: None,
    }
}

fn deletion(author: &str, sent_at: Millis, by_admin: Option<&str>) -> Event {
    Event::Deleted {
        chat: chat(),
        target: to(author, sent_at),
        by_admin: by_admin.map(Into::into),
    }
}

fn edit(sent_at: Millis, body: &str, edited_at: Millis, server_at: Option<Millis>) -> Event {
    Event::Edited(Box::new(Edited {
        chat: chat(),
        target: to("ana", sent_at),
        body: body.into(),
        ranges: Vec::new(),
        edited_at,
        server_at,
        previews: Vec::new(),
    }))
}

fn pin(author: &str, sent_at: Millis, pinned: bool, by: &str) -> Event {
    Event::Pinned {
        chat: chat(),
        target: to(author, sent_at),
        pinned,
        by: by.into(),
        at: NOW + 60 + Millis::from(!pinned),
    }
}

fn new_key(sent_at: Millis) -> Message {
    Message {
        id: MessageId::system(&"ana".into(), sent_at, "safety-number"),
        kind: MessageKind::System,
        system_text: Some("The safety number with Ana has changed".into()),
        system_action: Some(SystemAction::SafetyNumber {
            contact_id: "ana".into(),
        }),
        ..message("ana", sent_at)
    }
}

impl Fixture {
    /// The user looks at the chat "walks", which has nothing in it yet.
    fn new() -> Self {
        let time = TestRuntime::starting_at(NOW);
        let backend = FakeBackend::new(contact("me"), [Feature::ReadSync]);
        let app = app(&time, &backend);
        app.stores.session.update(|s| s.me = Some(contact("me")));
        for who in ["me", "ana", "bo"] {
            app.stores.contacts.update(|c| c.upsert(contact(who)));
        }
        for chat in [chat(), other_chat()] {
            let group = Conversation {
                id: chat.clone(),
                kind: ConversationKind::Group,
                ..Conversation::direct(&"me".into(), &"ana".into(), "")
            };
            app.stores.conversations.update(|c| c.upsert(group));
            let messages = &app.stores.messages;
            messages.update(|m| m.replace_window(&chat, Vec::new(), false, false));
        }
        app.stores.ui.update(|u| {
            u.set_window_focused(true);
            u.select_conversation(&chat(), Some(Place::Home));
        });
        let early = Rc::new(Early::default());
        let expiry = Expiry::new(Rc::clone(&app), NoPurges);
        let reads = ReadState::new(Rc::clone(&app), |_| ());
        let log = Rc::new(Log::default());
        let inbox = Inbox::new(
            Rc::clone(&app),
            Rc::clone(&early),
            Directory::new(Rc::clone(&app)),
            expiry.clone(),
            reads,
            Host(Rc::clone(&log)),
        );
        Self {
            time,
            backend,
            app,
            early,
            expiry,
            inbox,
            log,
        }
    }

    /// The same, with the user elsewhere.
    fn away() -> Self {
        let f = Self::new();
        f.app.stores.ui.update(|u| u.set_window_focused(false));
        f
    }

    fn apply(&mut self, event: Event, live: bool) {
        let inbox = self.inbox.clone();
        let applied = self
            .time
            .block_on(async move { inbox.apply(event, live).await });
        applied.unwrap();
        self.time.settle();
    }

    fn tell(&mut self, event: Event) {
        self.apply(event, true);
    }

    fn deliver(&mut self, message: Message) {
        self.tell(Event::Message {
            message: Box::new(message),
            server_at: None,
        });
    }

    fn stored(&mut self, id: &MessageId) -> Option<Message> {
        let id = id.clone();
        let get = self.app.archive.run(move |h| h.get(&id));
        self.time.block_on(get).unwrap()
    }

    fn shown(&self) -> Vec<Rc<Message>> {
        let messages = self.app.stores.messages.get();
        messages.window(&chat()).unwrap().messages().to_vec()
    }

    /// Texts of the system's lines.
    fn lines(&self) -> Vec<String> {
        let shown = self.shown();
        shown.iter().filter_map(|m| m.system_text.clone()).collect()
    }

    fn votes(&mut self, poll: &MessageId) -> Vec<(String, Vec<usize>)> {
        let stored = self.stored(poll).unwrap();
        let shown = self.shown().into_iter().find(|m| m.id == *poll).unwrap();
        assert_eq!(*shown, stored);
        let votes = stored.poll.unwrap().votes.into_iter();
        votes
            .map(|v| (v.voter_id.to_string(), v.option_indexes))
            .collect()
    }

    fn news(&self) -> Vec<String> {
        self.log.news.take()
    }

    /// Without the messages themselves.
    fn activity(&self) -> Vec<String> {
        let news = self.news().into_iter();
        news.filter(|n| !n.starts_with("message")).collect()
    }

    fn unread_activity(&self) -> Vec<Millis> {
        self.app
            .stores
            .local
            .get()
            .unread_activity(&chat())
            .to_vec()
    }

    fn unread(&self) -> u32 {
        self.app.stores.conversations.get().unread(&chat()).count
    }

    fn preview(&self) -> Rc<Message> {
        let conversations = self.app.stores.conversations.get();
        conversations.last_message(&chat()).cloned().unwrap()
    }
}

// Messages

#[test]
fn a_message_is_stored_shown_counted_and_told_once() {
    let mut f = Fixture::away();
    let stores = f.app.stores.clone();
    stores
        .typing
        .update(|t| t.set(&chat(), &"ana".into(), true, NOW));
    stores.local.update(|l| l.set_archived(&chat(), true));
    f.deliver(message("ana", 1));
    assert_eq!(f.shown().len(), 1);
    assert_eq!(f.preview().id, id("ana", 1));
    assert_eq!(f.unread(), 1);
    assert!(stores.typing.get().who(&chat()).is_empty());
    assert!(!stores.local.get().conversation(&chat()).unwrap().archived);
    assert_eq!(f.news(), ["message ana:1 true"]);
    // Told a second time, the archive is the user's again.
    stores.local.update(|l| l.set_archived(&chat(), true));
    f.deliver(message("ana", 1));
    assert_eq!((f.unread(), f.shown().len()), (1, 1));
    assert!(stores.local.get().conversation(&chat()).unwrap().archived);
    assert!(f.news().is_empty());
    assert_eq!(f.log.handled.get(), 2);
}

#[test]
fn what_waited_behind_the_first_sync_is_told_as_such() {
    let mut f = Fixture::away();
    let event = Event::Message {
        message: Box::new(message("ana", 1)),
        server_at: None,
    };
    f.apply(event, false);
    assert_eq!(f.news(), ["message ana:1 false"]);
}

#[test]
fn a_message_the_user_looks_at_is_read_and_takes_the_marker_along() {
    let mut f = Fixture::new();
    let stores = f.app.stores.clone();
    f.deliver(message("ana", 1));
    assert_eq!(f.unread(), 0);
    assert!(f.backend.take_asked()[0].contains("ana:1"));
    let read_up_to = |f: &Fixture| f.app.stores.conversations.get().read_cursor(&chat());
    let first = read_up_to(&f);
    assert!(first.is_some());
    stores.ui.update(|u| u.set_unread_marker(&chat(), first));
    f.deliver(message("ana", 2));
    assert_ne!(read_up_to(&f), first);
    assert_eq!(stores.ui.get().unread_marker(&chat()), read_up_to(&f));
    // One that unread messages left behind stays where it is.
    stores.ui.update(|u| u.set_unread_marker(&chat(), first));
    f.deliver(message("ana", 3));
    assert_eq!(stores.ui.get().unread_marker(&chat()), first);
}

#[test]
fn a_chat_kept_unread_by_hand_reads_nothing() {
    let mut f = Fixture::new();
    f.app
        .stores
        .local
        .update(|l| l.set_marked_unread(&chat(), true));
    f.deliver(message("ana", 1));
    assert_eq!(f.unread(), 1);
    assert!(f.backend.take_asked().is_empty());
}

#[test]
fn what_is_gone_does_not_come_back() {
    let mut f = Fixture::away();
    f.expiry.remember(id("ana", 1));
    f.log.deleted.borrow_mut().insert(id("ana", 2));
    f.deliver(message("ana", 1));
    f.deliver(message("ana", 2));
    let past = Message {
        expires_at: Some(NOW),
        ..message("ana", 3)
    };
    f.deliver(past);
    assert!(f.expiry.was_purged(&id("ana", 3)));
    // An edit of one does not bring it back either.
    f.tell(edit(2, "edited", NOW, None));
    f.deliver(message("ana", 2));
    assert!(f.shown().is_empty() && f.news().is_empty());
    assert_eq!(f.log.handled.get(), 4);
}

#[test]
fn a_cleared_chat_goes_by_the_servers_clock() {
    let mut f = Fixture::away();
    f.log.cleared.set(Some(100));
    for (sent_at, server_at) in [(1, None), (200, Some(100)), (2, Some(101))] {
        f.tell(Event::Message {
            message: Box::new(message("ana", sent_at)),
            server_at,
        });
    }
    let shown: Vec<_> = f.shown().iter().map(|m| m.sent_at).collect();
    assert_eq!(shown, [1, 2]);
}

#[test]
fn a_changed_key_takes_the_badge_away_once_and_writes_one_line() {
    let mut f = Fixture::away();
    let trust = |f: &Fixture| f.app.stores.identities.get().trust(&"ana".into());
    let verify = |f: &Fixture| {
        let verified = KnownTrust::Key(IdentityTrust::Verified);
        f.app
            .stores
            .identities
            .update(|i| i.set_trust(&"ana".into(), verified));
    };
    let untrusted = Some(KnownTrust::Key(IdentityTrust::Untrusted));
    verify(&f);
    f.deliver(new_key(1));
    assert_eq!(trust(&f), untrusted);
    // The same line again, after the user verified the new key.
    verify(&f);
    f.deliver(new_key(1));
    assert!(f.app.stores.identities.get().is_verified(&"ana".into()));
    // Another change right after needs no second line, but the badge goes.
    f.deliver(new_key(2));
    assert_eq!(trust(&f), untrusted);
    assert_eq!(f.lines().len(), 1);
    f.deliver(message("ana", 3));
    f.deliver(new_key(4));
    assert_eq!(f.lines().len(), 2);
}

#[test]
fn only_a_real_message_brings_a_deleted_or_unknown_chat() {
    let mut f = Fixture::away();
    let stranger = ConversationId::direct(&"eve".into());
    f.app
        .stores
        .local
        .update(|l| l.mark_deleted(&stranger, NOW));
    let from_eve = |sent_at, kind| Message {
        kind,
        ..Message::new(stranger.clone(), "eve".into(), sent_at)
    };
    f.deliver(from_eve(1, MessageKind::System));
    let listed = |f: &Fixture| f.app.stores.conversations.get().get(&stranger).is_some();
    assert!(f.app.stores.local.get().is_deleted(&stranger));
    assert!(!listed(&f));
    f.deliver(from_eve(2, MessageKind::Normal));
    assert!(!f.app.stores.local.get().is_deleted(&stranger));
    assert!(listed(&f));
}

#[test]
fn a_line_of_the_system_neither_moves_nor_unarchives_a_chat() {
    let mut f = Fixture::away();
    f.app.stores.local.update(|l| l.set_archived(&chat(), true));
    f.deliver(new_key(NOW));
    let activity = |f: &Fixture| {
        f.app
            .stores
            .conversations
            .get()
            .get(&chat())
            .unwrap()
            .last_activity_at
    };
    assert!(
        f.app
            .stores
            .local
            .get()
            .conversation(&chat())
            .unwrap()
            .archived
    );
    assert_eq!(activity(&f), 0);
    assert_eq!(f.preview().id, new_key(NOW).id);
    f.deliver(message("ana", 5));
    assert_eq!(activity(&f), 5);
}

#[test]
fn the_copy_of_a_send_still_settling_is_not_the_newest() {
    let mut f = Fixture::away();
    let row = |status| Message {
        id: MessageId::pending("n1"),
        nonce: Some("n1".into()),
        status,
        ..message("me", 9)
    };
    f.deliver(message("ana", 1));
    f.app
        .stores
        .messages
        .update(|m| m.append_live(row(MessageStatus::Pending)));
    f.deliver(message("me", 9));
    assert_eq!(f.preview().id, id("ana", 1));
    // One that failed settles never, so it holds nothing up.
    f.app
        .stores
        .messages
        .update(|m| m.append_live(row(MessageStatus::Failed)));
    f.deliver(message("me", 10));
    assert_eq!(f.preview().id, id("me", 10));
}

#[test]
fn writing_from_the_phone_accepts_the_chat_and_reads_it() {
    let mut f = Fixture::away();
    f.deliver(message("ana", 1));
    f.deliver(message("me", 2));
    assert!(f.app.stores.local.get().accepted_here(&chat()));
    assert_eq!(f.unread(), 0);
}

// Changes to messages

#[test]
fn edits_apply_in_their_order_and_to_the_preview() {
    let mut f = Fixture::away();
    f.deliver(message("ana", 1));
    f.tell(edit(1, "second", 20, None));
    f.tell(edit(1, "first", 10, None));
    assert_eq!(f.stored(&id("ana", 1)).unwrap().body, "second");
    assert_eq!(f.shown()[0].body, "second");
    assert_eq!(f.preview().body, "second");
    f.tell(edit(1, "too late", 30, Some(2 * DAY + 2)));
    f.tell(edit(1, "in time", 40, Some(2 * DAY + 1)));
    let edited = f.stored(&id("ana", 1)).unwrap();
    assert_eq!((&*edited.body, edited.edits), ("in time", Some(2)));
}

#[test]
fn a_deletion_takes_content_count_and_files() {
    let mut f = Fixture::away();
    f.deliver(message("ana", 1));
    f.news();
    f.tell(deletion("ana", 1, Some("bo")));
    let left = f.stored(&id("ana", 1)).unwrap();
    assert!(left.deleted && left.body.is_empty());
    assert_eq!(left.deleted_by, Some("bo".into()));
    assert!(f.preview().deleted);
    assert_eq!(f.unread(), 0);
    assert_eq!(f.log.released.take(), [id("ana", 1)]);
    assert_eq!(f.news(), ["removed ana:1"]);
    // Nothing attaches to it now.
    f.tell(reaction(to("ana", 1), "bo", "👍", false));
    f.tell(pin("ana", 1, true, "bo"));
    let left = f.stored(&id("ana", 1)).unwrap();
    assert!(left.reactions.is_empty() && left.pinned.is_none());
    assert!(f.lines().is_empty());
}

#[test]
fn changes_that_beat_their_message_wait_for_it() {
    let mut f = Fixture::away();
    f.tell(reaction(to("ana", 1), "bo", "👍", false));
    f.tell(edit(1, "edited", 20, None));
    f.tell(deletion("ana", 2, None));
    f.deliver(message("ana", 1));
    f.deliver(message("ana", 2));
    let first = f.stored(&id("ana", 1)).unwrap();
    assert_eq!((&*first.body, first.reactions.len()), ("edited", 1));
    assert!(f.stored(&id("ana", 2)).unwrap().deleted);
    assert!(f.log.released.take().is_empty());
}

#[test]
fn a_pin_is_said_once_and_an_unpin_not_at_all() {
    let mut f = Fixture::away();
    f.app.stores.contacts.update(|c| {
        let mut ana = contact("ana");
        ana.name = "\u{202e}Ana".into();
        c.upsert(ana);
    });
    f.deliver(message("bo", 1));
    f.tell(pin("bo", 1, true, "ana"));
    f.tell(pin("bo", 1, true, "ana"));
    assert_eq!(f.stored(&id("bo", 1)).unwrap().pinned, Some(true));
    assert_eq!(f.lines(), ["Ana pinned a message"]);
    let line = f.preview();
    let to_it = SystemAction::GoToMessage {
        message_id: id("bo", 1),
    };
    assert_eq!(line.system_action, Some(to_it));
    f.tell(pin("bo", 1, false, "ana"));
    assert_eq!(f.stored(&id("bo", 1)).unwrap().pinned, None);
    assert_eq!(f.lines().len(), 1);
    f.tell(pin("bo", 1, true, "me"));
    assert_eq!(f.lines().last().unwrap(), "You pinned a message");
    // One not here can't be pointed to.
    f.tell(pin("bo", 77, true, "ana"));
    assert_eq!(f.lines().len(), 2);
}

#[test]
fn receipts_move_a_message_on_now_or_when_it_comes() {
    let mut f = Fixture::away();
    let receipt = |from: &str, sent_ats: &[Millis], kind| Event::Receipt {
        from: from.into(),
        sent_ats: sent_ats.to_vec(),
        kind,
    };
    f.deliver(message("me", 1));
    f.tell(receipt("ana", &[1, 2], ReceiptKind::Read));
    f.tell(receipt("ana", &[1], ReceiptKind::Delivered));
    f.tell(receipt("bo", &[1], ReceiptKind::Delivered));
    let first = f.stored(&id("me", 1)).unwrap();
    assert_eq!(first.status, MessageStatus::Read);
    let of = |m: &Message, who: &str| m.receipts.as_ref().unwrap()[&who.into()].status;
    assert_eq!(of(&first, "ana"), ReceiptStatus::Read);
    assert_eq!(of(&first, "bo"), ReceiptStatus::Delivered);
    assert_eq!(*f.shown()[0], first);
    f.deliver(message("me", 2));
    let second = f.stored(&id("me", 2)).unwrap();
    assert_eq!(
        (second.status, of(&second, "ana")),
        (MessageStatus::Read, ReceiptStatus::Read)
    );
}

// Reactions

#[test]
fn a_reaction_to_our_message_is_news_and_unread_until_read() {
    let mut f = Fixture::away();
    f.deliver(message("me", 1));
    f.deliver(message("ana", 2));
    f.news();
    f.tell(reaction(to("me", 1), "me", "👍", false));
    f.tell(reaction(to("ana", 2), "bo", "👍", false));
    f.tell(reaction(to("me", 1), "ana", "free text", false));
    assert!(f.news().is_empty() && f.unread_activity().is_empty());
    f.tell(reaction(to("me", 1), "ana", "👍", false));
    f.tell(reaction(to("me", 1), "ana", "👍", false));
    assert_eq!(f.news(), ["ana +👍 me:1 true"]);
    assert_eq!(f.log.told.borrow()[0].reactions.len(), 2);
    assert_eq!(f.unread_activity(), [1]);
    // It is no unread message.
    assert_eq!(f.unread(), 1);
}

/// As one made here does.
#[test]
fn a_reaction_made_on_the_phone_counts_for_the_quick_ones_if_it_is_a_new_one() {
    let mut f = Fixture::away();
    f.deliver(message("ana", 1));
    let first = |f: &Fixture| f.app.stores.local.get().quick_reactions()[0].to_owned();
    let usual = first(&f);
    f.tell(reaction(to("ana", 1), "bo", "🐢", false));
    f.tell(reaction(to("ana", 1), "me", "🐢", false));
    f.tell(reaction(to("ana", 1), "me", "🐢", true));
    assert_eq!(first(&f), usual);
    f.tell(reaction(to("ana", 1), "me", "🦆", false));
    assert_eq!(first(&f), "🦆");
}

#[test]
fn a_reaction_the_user_sees_is_read_at_once() {
    let mut f = Fixture::new();
    f.deliver(message("me", 1));
    f.backend.take_asked();
    f.tell(reaction(to("me", 1), "ana", "👍", false));
    assert!(f.unread_activity().is_empty());
    assert_eq!(f.backend.take_asked(), ["read sync group:walks me:1"]);
}

#[test]
fn a_reaction_replaced_or_taken_back() {
    let mut f = Fixture::away();
    f.deliver(message("me", 1));
    f.news();
    for (who, emoji, remove) in [
        ("bo", "😮", false),
        ("ana", "👍", false),
        ("ana", "❤️", false),
        ("ana", "👍", true),
        ("ana", "❤️", true),
    ] {
        f.tell(reaction(to("me", 1), who, emoji, remove));
    }
    let expected = ["bo +😮", "ana +👍", "ana +❤️", "ana -❤️"];
    assert_eq!(f.news(), expected.map(|n| format!("{n} me:1 true")));
    // Bo's still waits to be read.
    assert_eq!(f.unread_activity(), [1]);
    f.tell(reaction(to("me", 1), "bo", "😮", true));
    assert!(f.unread_activity().is_empty());
}

#[test]
fn a_reaction_reaches_into_no_other_chat() {
    let mut f = Fixture::away();
    f.deliver(message("me", 1));
    f.news();
    let Event::Reaction {
        target, reaction, ..
    } = reaction(to("me", 1), "ana", "👍", false)
    else {
        unreachable!()
    };
    f.tell(Event::Reaction {
        chat: other_chat(),
        target,
        reaction,
        remove: false,
        server_at: None,
    });
    assert!(f.stored(&id("me", 1)).unwrap().reactions.is_empty());
    assert!(f.news().is_empty());
}

#[test]
fn a_reaction_that_beat_our_message_is_news_when_it_comes() {
    let mut f = Fixture::away();
    f.tell(reaction(to("me", 1), "ana", "👍", false));
    f.tell(reaction(to("me", 1), "ana", "👍", true));
    f.tell(reaction(to("me", 3), "ana", "👍", false));
    f.time
        .advance(Duration::from_millis((24 * HOUR + 1).try_into().unwrap()));
    f.tell(reaction(to("me", 2), "ana", "👍", false));
    f.tell(reaction(to("me", 2), "ana", "❤️", false));
    assert!(f.news().is_empty());
    for sent_at in [1, 2, 3] {
        f.deliver(message("me", sent_at));
    }
    assert_eq!(f.activity(), ["ana +❤️ me:2 true"]);
    assert_eq!(f.unread_activity(), [2]);
    // For a send from here it is told once the send has settled.
    f.apply(reaction(to("me", 4), "ana", "👍", false), false);
    let sent = Rc::new(Message {
        reactions: vec![Reaction {
            emoji: "👍".into(),
            author_id: "ana".into(),
            at: NOW + 50,
        }],
        ..message("me", 4)
    });
    let inbox = f.inbox.clone();
    f.time
        .block_on(async move { inbox.sent(&sent).await })
        .unwrap();
    assert_eq!(f.activity(), ["ana +👍 me:4 false"]);
}

#[test]
fn a_deletion_ends_unread_reactions() {
    let mut f = Fixture::away();
    f.deliver(message("me", 1));
    f.tell(reaction(to("me", 1), "ana", "👍", false));
    f.tell(deletion("me", 1, None));
    assert!(f.unread_activity().is_empty());
}

#[test]
fn a_send_hears_who_took_a_reaction_back() {
    let mut f = Fixture::away();
    let watch = f.early.taken_back.watch(&id("me", 1));
    f.tell(reaction(to("me", 1), "bo", "👍", false));
    f.tell(reaction(to("me", 1), "ana", "👍", true));
    f.tell(reaction(to("me", 2), "bo", "👍", true));
    assert!(watch.has(&"ana".into()) && !watch.has(&"bo".into()));
}

// Polls

#[test]
fn votes_count_by_their_number_and_only_for_what_the_poll_has() {
    let mut f = Fixture::away();
    f.deliver(poll("ana", 1, true));
    f.deliver(poll("ana", 2, false));
    let bo = |choice: &[usize], count| vote(to("ana", 1), "bo", choice, count, NOW);
    f.tell(bo(&[2], 3));
    f.tell(bo(&[0], 2));
    f.tell(bo(&[7], 9));
    f.tell(vote(to("ana", 1), "me", &[0, 2], 1, NOW));
    let expected = [("bo".into(), vec![2]), ("me".into(), vec![0, 2])];
    assert_eq!(f.votes(&id("ana", 1)), expected);
    f.tell(vote(to("ana", 2), "bo", &[0, 1], 1, NOW));
    assert!(f.votes(&id("ana", 2)).is_empty());
    f.tell(bo(&[], 4));
    assert_eq!(f.votes(&id("ana", 1))[0], ("bo".into(), vec![]));
    // None of it is news: the polls are Ana's.
    assert!(f.activity().is_empty());
}

#[test]
fn a_vote_or_an_end_reaches_into_no_other_chat() {
    let mut f = Fixture::away();
    f.deliver(poll("ana", 1, true));
    let (Event::PollVote { vote, .. }, target) =
        (vote(to("ana", 1), "bo", &[0], 1, NOW), to("ana", 1))
    else {
        unreachable!()
    };
    f.tell(Event::PollVote {
        chat: other_chat(),
        target: target.clone(),
        vote,
        server_at: None,
    });
    f.tell(Event::PollEnded {
        chat: other_chat(),
        target,
        at: NOW,
        server_at: None,
    });
    let stored = f.stored(&id("ana", 1)).unwrap().poll.unwrap();
    assert!(stored.votes.is_empty() && !stored.ended);
    assert!(f.lines().is_empty());
}

#[test]
fn an_end_is_said_once_and_stops_later_votes() {
    let mut f = Fixture::away();
    f.deliver(poll("ana", 1, true));
    // Bo names a poll of his own, which there is not.
    f.tell(end("bo", 1, NOW + 500));
    assert!(f.lines().is_empty());
    for _ in 0..2 {
        f.tell(end("ana", 1, NOW + 500));
    }
    f.tell(vote(to("ana", 1), "bo", &[1], 1, NOW + 400));
    f.tell(vote(to("ana", 1), "me", &[0], 1, NOW + 600));
    f.deliver(poll("ana", 1, true));
    assert_eq!(f.votes(&id("ana", 1)), [("bo".into(), vec![1])]);
    let name = contact("ana").name;
    assert_eq!(f.lines(), [format!("{name} ended the poll: Where to eat?")]);
    assert_eq!(f.preview().kind, MessageKind::System);
    assert_eq!(f.activity(), ["ana ended ana:1 true"]);
}

#[test]
fn our_own_end_from_the_phone_is_a_line_but_no_news() {
    let mut f = Fixture::away();
    f.deliver(poll("me", 1, true));
    f.tell(end("me", 1, NOW));
    assert_eq!(f.lines(), ["You ended the poll: Where to eat?"]);
    assert!(f.activity().is_empty());
}

#[test]
fn a_changed_choice_in_our_poll_is_news() {
    let mut f = Fixture::away();
    f.deliver(poll("me", 1, true));
    let bo = |choice: &[usize], count| vote(to("me", 1), "bo", choice, count, NOW);
    f.tell(vote(to("me", 1), "me", &[0], 1, NOW));
    f.tell(vote(to("me", 1), "ana", &[], 1, NOW));
    assert!(f.activity().is_empty());
    f.tell(bo(&[1, 2], 1));
    f.tell(bo(&[1, 2], 1));
    f.tell(bo(&[2, 1], 2));
    assert_eq!(f.activity(), ["bo voted me:1 true"]);
    f.tell(bo(&[2], 3));
    f.tell(bo(&[0], 2));
    f.tell(bo(&[], 4));
    assert_eq!(f.activity(), ["bo voted me:1 true"]);
    assert_eq!(f.unread_activity(), [1]);
    assert_eq!(f.unread(), 0);
}

#[test]
fn votes_and_an_end_that_beat_the_poll_are_news_with_it() {
    let mut f = Fixture::away();
    for _ in 0..2 {
        f.apply(end("ana", 1, NOW + 500), false);
    }
    f.tell(vote(to("ana", 1), "bo", &[1], 1, NOW + 400));
    for (who, choice, count) in [("bo", 1, 1), ("bo", 2, 2), ("bo", 2, 2), ("ana", 0, 1)] {
        f.tell(vote(to("me", 2), who, &[choice], count, NOW));
    }
    f.deliver(poll("ana", 1, true));
    assert_eq!(f.votes(&id("ana", 1)), [("bo".into(), vec![1])]);
    assert!(f.stored(&id("ana", 1)).unwrap().poll.unwrap().ended);
    assert_eq!(f.lines().len(), 1);
    assert_eq!(f.activity(), ["ana ended ana:1 false"]);
    f.deliver(poll("me", 2, true));
    assert_eq!(f.activity(), ["bo voted me:2 true", "ana voted me:2 true"]);
}

#[test]
fn news_that_waits_is_forgotten_with_a_stop() {
    let mut f = Fixture::away();
    f.tell(vote(to("me", 1), "bo", &[1], 1, NOW));
    f.tell(reaction(to("me", 1), "ana", "👍", false));
    f.inbox.stop();
    f.deliver(poll("me", 1, true));
    assert_eq!(f.votes(&id("me", 1)).len(), 1);
    assert!(f.activity().is_empty());
}

#[test]
fn a_deleted_poll_takes_no_vote() {
    let mut f = Fixture::away();
    f.deliver(poll("ana", 1, true));
    f.tell(deletion("ana", 1, None));
    f.tell(vote(to("ana", 1), "bo", &[0], 1, NOW));
    let left = f.stored(&id("ana", 1)).unwrap();
    assert!(left.deleted && left.poll.is_none());
}

#[test]
fn a_stored_message_has_its_place() {
    let mut f = Fixture::away();
    f.deliver(message("ana", 900));
    f.deliver(message("bo", 1));
    let places: Vec<Option<Seq>> = f.shown().iter().map(|m| m.seq).collect();
    assert!(places[0].is_some() && places[0] < places[1]);
    assert_eq!(f.preview().id, id("bo", 1));
}
