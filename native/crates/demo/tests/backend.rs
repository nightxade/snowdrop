//! What the demo answers, and what it refuses.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;

use common::NOW;
use snowdrop_core::backend::{
    AvatarChange, ChatBackend, EditInput, Event, Feature, FileData, GroupChange, HistoryBoundary,
    HistoryPage, HistoryQuery, IdentityTrust, Lookup, Media, MessageRef, NewGroup, OutgoingContent,
    OutgoingFile, OutgoingPoll, OutgoingPreview, OutgoingText, PinInput, PollVoteInput,
    ProfileUpdate, ReactInput, RequestAnswer, SendInput,
};
use snowdrop_core::testing::TestRuntime;
use snowdrop_core::{Error, ErrorKind, Outcome, Result, Subscription};
use snowdrop_demo::{DemoBackend, Options, Phone};
use snowdrop_domain::avatar::AvatarRef;
use snowdrop_domain::conversation::{Conversation, GroupPermission};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Attachment, StickerContent};
use snowdrop_domain::recipient::RecipientQuery;
use snowdrop_domain::{ContactId, ConversationId, Message};

struct Fixture {
    time: TestRuntime,
    demo: DemoBackend,
    events: Rc<RefCell<Vec<Event>>>,
    _listening: Subscription,
}

impl Fixture {
    /// Connected, with nothing heard yet.
    fn new() -> Self {
        Self::with(Options::default())
    }

    fn with(options: Options) -> Self {
        let mut f = Self::offline(options);
        f.ask(|d| async move { d.connect().await }).unwrap();
        f.events.take();
        f
    }

    fn offline(options: Options) -> Self {
        let time = TestRuntime::starting_at(NOW);
        let options = Options { seed: 7, ..options };
        let demo = DemoBackend::new(time.runtime.clone(), options);
        let events: Rc<RefCell<Vec<Event>>> = Rc::default();
        let into = Rc::clone(&events);
        let listening = demo.subscribe(Rc::new(move |event| into.borrow_mut().push(event.clone())));
        Self {
            time,
            demo,
            events,
            _listening: listening,
        }
    }

    fn ask<T: 'static, W: Future<Output = T> + 'static>(
        &mut self,
        what: impl FnOnce(DemoBackend) -> W,
    ) -> T {
        self.time.block_on(what(self.demo.clone()))
    }

    fn advance(&mut self, ms: u64) {
        self.time.advance(Duration::from_millis(ms));
    }

    fn chat(&self, key: &str) -> ConversationId {
        self.demo.world(|w| w.keys[key].clone())
    }

    fn person(&self, key: &str) -> ContactId {
        self.demo.world(|w| w.people[key].clone())
    }

    fn me(&self) -> ContactId {
        self.demo.world(|w| w.me.clone())
    }

    fn conversation(&self, chat: &ConversationId) -> Conversation {
        self.demo.world(|w| w.chats[chat].conversation.clone())
    }

    fn history(&self, chat: &ConversationId) -> Vec<Message> {
        self.demo.world(|w| w.chats[chat].history.clone())
    }

    fn message(&self, chat: &ConversationId, sent_at: Millis) -> Message {
        let mut history = self.history(chat).into_iter();
        history.find(|m| m.sent_at == sent_at).unwrap()
    }

    fn send(&mut self, chat: &ConversationId, body: &str) -> Result<Millis> {
        let input = send(chat, text(body));
        self.ask(|d| async move { d.send(input).await.map(|r| r.sent_at) })
    }

    fn page(
        &mut self,
        chat: &ConversationId,
        limit: usize,
        before: Option<&Message>,
    ) -> HistoryPage {
        let query = HistoryQuery {
            before: before.map(|m| HistoryBoundary {
                cursor: None,
                id: m.id.clone(),
                sent_at: m.sent_at,
            }),
            limit,
        };
        let chat = chat.clone();
        self.ask(|d| async move { d.history(&chat, query).await })
            .unwrap()
    }

    fn update(&mut self, chat: &ConversationId, change: GroupChange) -> Result<()> {
        let chat = chat.clone();
        self.ask(|d| async move { d.update_group(&chat, change).await })
    }

    fn look_up(&mut self, query: RecipientQuery) -> Lookup {
        self.ask(|d| async move { d.look_up(query).await }).unwrap()
    }

    fn contact_is(
        &self,
        who: &ContactId,
        is: impl Fn(&snowdrop_domain::contact::Contact) -> bool,
    ) -> bool {
        self.demo.world(|w| is(&w.contacts[who]))
    }

    fn messages_heard(&self) -> usize {
        let events = self.events.borrow();
        events
            .iter()
            .filter(|e| matches!(e, Event::Message { .. }))
            .count()
    }
}

fn text(body: &str) -> OutgoingText {
    OutgoingText {
        body: body.to_owned(),
        ranges: Vec::new(),
        files: Vec::new(),
        custom_emoji: Vec::new(),
        preview: None,
    }
}

fn send(chat: &ConversationId, text: OutgoingText) -> SendInput {
    SendInput {
        chat: chat.clone(),
        content: OutgoingContent::Text(text),
        quote: None,
    }
}

fn picture(bytes: usize) -> OutgoingFile {
    OutgoingFile {
        name: "a.png".to_owned(),
        content_type: "image/png".to_owned(),
        data: FileData::Memory(vec![7; bytes].into()),
        size: Some((3, 4)),
        voice_note: false,
    }
}

fn phone(number: &str) -> RecipientQuery {
    RecipientQuery::Phone(number.to_owned())
}

#[test]
fn it_connects_and_says_so() {
    let mut f = Fixture::offline(Options::default());
    f.ask(|d| async move { d.connect().await }).unwrap();
    let told: Vec<String> = f.events.take().iter().map(|e| format!("{e:?}")).collect();
    assert_eq!(
        told,
        ["Status(Connecting)", "Status(Online)", "CaughtUp(None)"]
    );
    f.ask(|d| async move { d.disconnect().await }).unwrap();
    f.ask(|d| async move { d.disconnect().await }).unwrap();
    assert_eq!(format!("{:?}", f.events.take()), "[Status(Offline)]");
    let error = f.send(&f.chat("dm-ines"), "hi").unwrap_err();
    assert_eq!(
        (error.detail.as_str(), error.outcome),
        ("Not connected", Outcome::NotSent)
    );
}

#[test]
fn history_comes_newest_page_first() {
    let mut f = Fixture::new();
    let chat = f.chat("orchard-eng");
    let all = f.history(&chat);
    let first = f.page(&chat, 10, None);
    assert_eq!(first.messages, all[all.len() - 10..]);
    assert!(first.has_more_before && first.read_up_to.is_some());
    let second = f.page(&chat, 10, first.messages.first());
    assert_eq!(second.messages, all[all.len() - 20..all.len() - 10]);
    assert_eq!(second.read_up_to, None);
    let whole = f.page(&chat, all.len(), None);
    assert_eq!(
        (whole.messages.len(), whole.has_more_before),
        (all.len(), false)
    );

    f.demo.set_history_delay(Duration::from_secs(2));
    f.page(&chat, 10, None);
    assert_eq!(f.time.runtime.now(), NOW + 2_000);
}

#[test]
fn a_sent_message_has_its_own_time_and_is_received_and_read() {
    let mut f = Fixture::new();
    let chat = f.chat("orchard-eng");
    let sent = [
        f.send(&chat, "hi").unwrap(),
        f.send(&chat, "again").unwrap(),
    ];
    assert_eq!(sent, [NOW, NOW + 1]);
    assert_eq!(f.history(&chat).last().unwrap().body, "again");
    assert_eq!(f.conversation(&chat).last_activity_at, NOW + 1);
    f.advance(10_000);
    let heard = f.events.take();
    assert_eq!(heard.len(), 4);
    assert!(heard.iter().all(|e| matches!(e, Event::Receipt { .. })));
}

#[test]
fn small_files_are_kept_with_the_message() {
    let mut f = Fixture::new();
    let chat = f.chat("dm-ines");
    let input = OutgoingText {
        files: vec![
            picture(2),
            OutgoingFile {
                content_type: String::new(),
                voice_note: true,
                size: None,
                ..picture(1)
            },
            picture(1_500_001),
        ],
        preview: Some(OutgoingPreview {
            url: "https://example.com".to_owned(),
            title: "Example".to_owned(),
            description: Some(String::new()),
            image: Some(picture(2)),
        }),
        ..text("https://example.com")
    };
    let input = send(&chat, input);
    let result = f.ask(|d| async move { d.send(input).await }).unwrap();
    let stored = f.message(&chat, result.sent_at);
    assert_eq!(result.attachments.as_ref(), Some(&stored.attachments));
    let urls: Vec<Option<&str>> = stored
        .attachments
        .iter()
        .map(|a| a.url.as_deref())
        .collect();
    let small = "data:image/png;base64,Bwc=";
    assert_eq!(
        urls,
        [
            Some(small),
            Some("data:application/octet-stream;base64,Bw=="),
            None
        ]
    );
    let first = &stored.attachments[0];
    assert_eq!(
        (first.size, first.width, first.height),
        (Some(2), Some(3), Some(4))
    );
    assert!(stored.attachments[1].voice_note && !first.voice_note);
    let preview = &stored.previews.unwrap()[0];
    assert_eq!(result.preview.as_ref(), Some(preview));
    assert_eq!(preview.description, None);
    let image = preview.image.as_ref().unwrap();
    assert_eq!(
        (image.url.as_deref(), &image.file_name),
        (Some(small), &None)
    );
}

#[test]
fn a_failure_asked_for_happens_once() {
    let mut f = Fixture::new();
    let chat = f.chat("dm-ines");
    let before = f.history(&chat).len();
    f.demo
        .fail_next(Error::new(ErrorKind::Unreachable, "made up"));
    assert_eq!(f.send(&chat, "x").unwrap_err().kind, ErrorKind::Unreachable);
    assert_eq!(f.history(&chat).len(), before);
    f.send(&chat, "x").unwrap();
}

#[test]
fn a_call_given_up_on_its_way_does_nothing() {
    let mut f = Fixture::with(Options {
        latency: Duration::from_millis(500),
        ..Options::default()
    });
    let chat = f.chat("dm-ines");
    let before = f.history(&chat).len();
    let (demo, input) = (f.demo.clone(), send(&chat, text("never sent")));
    let task = f.time.runtime.spawn(async move {
        demo.send(input).await.unwrap();
    });
    f.advance(499);
    drop(task);
    f.advance(60_000);
    assert_eq!(f.history(&chat).len(), before);
    f.send(&chat, "sent").unwrap();
    assert_eq!(f.history(&chat).len(), before + 1);
}

#[test]
fn the_users_messages_are_edited_reacted_to_and_deleted() {
    let mut f = Fixture::new();
    let chat = f.chat("dm-ines");
    let sent_at = f.send(&chat, "tpyo").unwrap();
    let edit = EditInput {
        chat: chat.clone(),
        target_sent_at: sent_at,
        body: "typo".to_owned(),
        ranges: Vec::new(),
        quote: None,
        custom_emoji: Vec::new(),
        preview: None,
    };
    let edited = f.ask(|d| async move { d.edit(edit).await }).unwrap();
    assert_eq!(edited.sent_at, sent_at + 1);
    for (emoji, remove, left) in [("👍", false, 1), ("🎉", false, 1), ("🎉", true, 0)] {
        let input = ReactInput {
            chat: chat.clone(),
            target: MessageRef {
                author: f.me(),
                sent_at,
            },
            emoji: emoji.to_owned(),
            remove,
        };
        f.ask(|d| async move { d.react(input).await }).unwrap();
        assert_eq!(f.message(&chat, sent_at).reactions.len(), left);
    }
    let message = f.message(&chat, sent_at);
    assert_eq!((message.body.as_str(), message.edits), ("typo", Some(1)));
    let there = chat.clone();
    f.ask(|d| async move { d.delete_for_everyone(&there, sent_at).await })
        .unwrap();
    assert!(f.message(&chat, sent_at).deleted);
    let there = chat.clone();
    let error = f.ask(|d| async move { d.delete_for_everyone(&there, 1).await });
    assert_eq!(error.unwrap_err().detail, "Message not found");
}

#[test]
fn an_admin_deletes_what_others_said_and_no_one_else_does() {
    let mut f = Fixture::new();
    let me = f.me();
    let theirs = |f: &Fixture, chat: &ConversationId| {
        let mut history = f.history(chat).into_iter();
        MessageRef::to(&history.find(|m| m.author_id != me && !m.deleted).unwrap())
    };
    let chat = f.chat("orchard-eng");
    let target = theirs(&f, &chat);
    for pin in [true, false] {
        let input = PinInput {
            chat: chat.clone(),
            target: target.clone(),
            pin,
            seconds: None,
        };
        f.ask(|d| async move { d.pin(input).await }).unwrap();
        assert_eq!(f.message(&chat, target.sent_at).pinned, Some(pin));
    }
    let (there, gone) = (chat.clone(), target.clone());
    f.ask(|d| async move { d.admin_delete(&there, &gone).await })
        .unwrap();
    let message = f.message(&chat, target.sent_at);
    assert_eq!(
        (message.deleted, message.deleted_by),
        (true, Some(me.clone()))
    );

    let books = f.chat("books");
    let target = theirs(&f, &books);
    let error = f.ask(|d| async move { d.admin_delete(&books, &target).await });
    assert_eq!(error.unwrap_err().detail, "Not a group admin");
}

#[test]
fn a_poll_is_voted_on_until_it_ends() {
    let mut f = Fixture::new();
    let chat = f.chat("orchard-eng");
    let input = SendInput {
        content: OutgoingContent::Poll(OutgoingPoll {
            question: "Lunch?".to_owned(),
            options: vec!["Yes".to_owned(), "No".to_owned()],
            allow_multiple: false,
        }),
        ..send(&chat, text(""))
    };
    let sent_at = f
        .ask(|d| async move { d.send(input).await })
        .unwrap()
        .sent_at;
    let poll = |f: &Fixture| f.message(&chat, sent_at).poll.unwrap();
    let vote = |f: &mut Fixture, option, vote_count| {
        let input = PollVoteInput {
            chat: chat.clone(),
            poll: MessageRef {
                author: f.me(),
                sent_at,
            },
            options: vec![option],
            vote_count,
        };
        f.ask(|d| async move { d.vote_poll(input).await }).unwrap();
    };
    vote(&mut f, 0, 1);
    vote(&mut f, 1, 2);
    assert_eq!(poll(&f).votes.len(), 1);
    assert_eq!(poll(&f).votes[0].option_indexes, [1]);
    let there = chat.clone();
    f.ask(|d| async move { d.end_poll(&there, sent_at).await })
        .unwrap();
    vote(&mut f, 0, 3);
    assert!(poll(&f).ended);
    assert_eq!(poll(&f).votes[0].option_indexes, [1]);
}

#[test]
fn people_talk_only_while_it_is_lively() {
    let mut f = Fixture::new();
    let chat = f.chat("dm-lucia");
    f.send(&chat, "anyone?").unwrap();
    f.advance(120_000);
    assert_eq!(f.messages_heard(), 0);
    f.demo.set_lively(true);
    f.demo.set_lively(true);
    f.send(&chat, "climbing?").unwrap();
    f.advance(4_000);
    let answered =
        f.events.borrow().iter().any(
            |e| matches!(e, Event::Message { message, .. } if message.conversation_id == chat),
        );
    assert!(answered);
    f.advance(120_000);
    f.ask(|d| async move { d.disconnect().await }).unwrap();
    assert!(!f.demo.is_lively());
    f.advance(10_000); // the last receipt
    f.events.take();
    f.advance(120_000);
    assert!(f.events.take().is_empty());
}

#[test]
fn a_group_is_changed_only_as_its_rules_allow() {
    let mut f = Fixture::new();
    let named = |title: &str| GroupChange {
        title: Some(title.to_owned()),
        ..GroupChange::default()
    };
    // Everyone may name this one, and only its admins may do the rest.
    let books = f.chat("books");
    assert!(!f.conversation(&books).admin_ids.contains(&f.me()));
    f.update(&books, named("Nook")).unwrap();
    assert_eq!(f.conversation(&books).title, "Nook");
    let line = f.history(&books).pop().unwrap();
    assert_eq!(
        line.system_text.unwrap(),
        "You changed the group name to \"Nook\"."
    );
    let before = f.conversation(&books);
    let someone = before.member_ids[1].clone();
    for change in [
        GroupChange {
            remove_members: vec![someone.clone()],
            ..named("x")
        },
        GroupChange {
            add_admins: vec![someone.clone()],
            ..GroupChange::default()
        },
        GroupChange {
            reset_link: true,
            ..GroupChange::default()
        },
    ] {
        let error = f.update(&books, change).unwrap_err();
        assert_eq!(error.detail, "Not allowed to do that in this group");
    }
    assert_eq!(f.conversation(&books), before);
    let direct = f.chat("dm-ines");
    assert_eq!(
        f.update(&direct, named("x")).unwrap_err().detail,
        "Not a group"
    );
}

#[test]
fn a_group_can_leave_its_details_and_members_to_admins() {
    use GroupPermission::{EveryMember, OnlyAdmins};
    let mut f = Fixture::new();
    let (nan, ines) = (f.person("nan"), f.person("ines"));
    for (who_adds, who_edits) in [(EveryMember, OnlyAdmins), (OnlyAdmins, EveryMember)] {
        let group = NewGroup {
            title: "Ours".to_owned(),
            members: vec![nan.clone()],
            avatar: None,
        };
        let made = f.ask(|d| async move { d.create_group(group).await });
        let chat = made.unwrap().id;
        // Nan is in charge from here on.
        let handed_over = GroupChange {
            add_admins: vec![nan.clone()],
            remove_admins: vec![f.me()],
            who_adds_members: Some(who_adds),
            who_edits_details: Some(who_edits),
            ..GroupChange::default()
        };
        f.update(&chat, handed_over).unwrap();
        let named = GroupChange {
            title: Some("Nook".to_owned()),
            ..GroupChange::default()
        };
        let joined = GroupChange {
            add_members: vec![ines.clone()],
            ..GroupChange::default()
        };
        assert_eq!(f.update(&chat, named).is_ok(), who_edits == EveryMember);
        assert_eq!(f.update(&chat, joined).is_ok(), who_adds == EveryMember);
    }
}

#[test]
fn a_timer_set_to_what_it_was_leaves_no_line() {
    let mut f = Fixture::new();
    let chat = f.chat("books");
    let mut lines = |seconds| {
        let there = chat.clone();
        f.ask(|d| async move { d.set_expire_timer(&there, seconds).await })
            .unwrap();
        f.history(&chat).len()
    };
    let before = lines(3600);
    assert_eq!(lines(3600), before);
    assert_eq!(lines(0), before + 1);
}

#[test]
fn a_group_we_left_stays_left_and_takes_no_messages() {
    let mut f = Fixture::new();
    let (chat, me) = (f.chat("books"), f.me());
    let open = f.conversation(&chat);
    let there = chat.clone();
    f.ask(|d| async move { d.leave_group(&there, &[]).await })
        .unwrap();
    f.events.take();
    f.demo
        .emit(Event::ConversationUpdated(Box::new(Conversation {
            title: "Renamed".to_owned(),
            ..open
        })));
    let heard = f.events.take();
    let [Event::ConversationUpdated(told)] = heard.as_slice() else {
        panic!("{heard:?}");
    };
    assert!(told.left && !told.member_ids.contains(&me));
    assert_eq!(told.title, "Renamed");
    assert_eq!(
        f.send(&chat, "still here").unwrap_err().detail,
        "Only admins can send messages in this group"
    );
}

#[test]
fn the_last_admin_names_another_before_leaving() {
    let mut f = Fixture::new();
    let nan = f.person("nan");
    let group = NewGroup {
        title: "Ours".to_owned(),
        members: vec![nan.clone()],
        avatar: Some(Media {
            content_type: "image/png".to_owned(),
            bytes: vec![7, 7].into(),
        }),
    };
    let made = f
        .ask(|d| async move { d.create_group(group).await })
        .unwrap();
    assert_eq!(
        made.avatar_url.as_deref(),
        Some("data:image/png;base64,Bwc=")
    );
    assert_eq!(made.member_ids, [f.me(), nan.clone()]);
    let leave = |f: &mut Fixture, admins: Vec<ContactId>| {
        let chat = made.id.clone();
        f.ask(|d| async move { d.leave_group(&chat, &admins).await })
    };
    let error = leave(&mut f, Vec::new()).unwrap_err();
    assert_eq!(error.detail, "Choose a new admin before leaving");
    let outsider = f.person("bram");
    leave(&mut f, vec![nan.clone(), outsider]).unwrap();
    assert_eq!(f.conversation(&made.id).admin_ids, [nan]);
}

#[test]
fn a_message_request_is_from_someone_unknown() {
    let mut f = Fixture::new();
    let (direct, group) = (f.chat("request-dm"), f.chat("request-group"));
    let stranger = f.conversation(&direct).member_ids[1].clone();
    assert!(f.contact_is(&stranger, |c| !c.in_contacts && !c.profile_sharing));
    assert!(f.history(&direct).iter().any(|m| !m.attachments.is_empty()));
    let answer = |f: &mut Fixture, chat: &ConversationId, answer| {
        let chat = chat.clone();
        f.ask(|d| async move { d.answer_request(&chat, answer).await })
    };
    answer(&mut f, &direct, RequestAnswer::Accept).unwrap();
    assert!(f.contact_is(&stranger, |c| c.profile_sharing));
    answer(&mut f, &group, RequestAnswer::Delete).unwrap();
    let left = f.ask(|d| async move { d.conversations().await }).unwrap();
    assert!(left.iter().all(|c| c.id != group));
    answer(&mut f, &group, RequestAnswer::Accept).unwrap_err();
}

#[test]
fn nothing_arrives_from_someone_blocked_or_in_a_blocked_group() {
    let mut f = Fixture::new();
    let (direct, group) = (f.chat("request-dm"), f.chat("request-group"));
    let me = f.me();
    let (stranger, member) = (
        f.conversation(&direct).member_ids[1].clone(),
        f.conversation(&group).member_ids[1].clone(),
    );
    let block = |f: &mut Fixture, chat: &ConversationId, blocked| {
        let chat = chat.clone();
        f.ask(|d| async move { d.set_blocked(&chat, blocked).await })
            .unwrap();
    };
    let say = |f: &Fixture, chat: &ConversationId, who: &ContactId, sent_at| {
        f.demo
            .deliver(Message::new(chat.clone(), who.clone(), sent_at));
        f.messages_heard()
    };
    block(&mut f, &direct, true);
    assert_eq!(say(&f, &direct, &stranger, 1), 0);
    assert!(f.history(&direct).iter().all(|m| m.sent_at != 1));
    // The user's own, from another device, is not from them.
    assert_eq!(say(&f, &direct, &me, 2), 1);
    block(&mut f, &direct, false);
    assert!(f.contact_is(&stranger, |c| c.profile_sharing));
    assert_eq!(say(&f, &direct, &stranger, 3), 2);
    block(&mut f, &group, true);
    assert_eq!(say(&f, &group, &member, 4), 2);
    block(&mut f, &group, false);
    assert_eq!(say(&f, &group, &member, 5), 3);
    // A person can be blocked before there is a chat with them.
    let perrin = f.person("perrin");
    block(&mut f, &ConversationId::direct(&perrin), true);
    assert!(f.contact_is(&perrin, |c| c.blocked));
}

#[test]
fn a_changed_safety_number_holds_messages_until_it_is_accepted() {
    let mut f = Fixture::new();
    let (chat, annika) = (f.chat("dm-annika"), f.person("annika"));
    let error = f.send(&chat, "hi").unwrap_err();
    assert_eq!(
        (error.kind, error.untrusted),
        (ErrorKind::SendFailed, vec![annika.clone()])
    );
    let number = |f: &mut Fixture| {
        let who = annika.clone();
        f.ask(|d| async move { d.safety_number(&who).await })
            .unwrap()
            .unwrap()
    };
    let shown = number(&mut f);
    assert_eq!(shown.trust, IdentityTrust::Untrusted);
    assert_eq!(shown.qr.unwrap().len(), 60);
    let who = annika.clone();
    f.ask(|d| async move { d.approve_identity(&who).await })
        .unwrap();
    f.send(&chat, "hi").unwrap();

    let verify = |f: &mut Fixture, digits: String| {
        let who = annika.clone();
        f.ask(|d| async move { d.verify_identity(&who, &digits).await })
    };
    verify(&mut f, shown.digits.clone()).unwrap();
    assert_eq!(number(&mut f).trust, IdentityTrust::Verified);
    f.demo.change_identity(&annika);
    assert_eq!(
        verify(&mut f, shown.digits).unwrap_err().kind,
        ErrorKind::User
    );
    assert_eq!(number(&mut f).trust, IdentityTrust::Untrusted);
}

#[test]
fn a_pack_is_installed_from_a_sticker_someone_sent() {
    let mut f = Fixture::new();
    let sent = f.demo.world(|w| {
        let all = w.chats.values().flat_map(|c| &c.history);
        let mut stickers = all.filter_map(|m| m.sticker.clone());
        stickers
            .find(|s| s.pack_id == "3c0ffee5ab1e4d2790a8d1f06b7c4e19")
            .unwrap()
    });
    let pack = |f: &mut Fixture| {
        let sticker = sent.clone();
        f.ask(|d| async move { d.sticker_pack(&sticker).await })
            .unwrap()
    };
    let listed = |f: &mut Fixture| {
        let packs = f.ask(|d| async move { d.sticker_packs().await }).unwrap();
        packs.into_iter().map(|p| p.title).collect::<Vec<_>>()
    };
    let install = |f: &mut Fixture| {
        let sticker = sent.clone();
        f.ask(|d| async move { d.install_sticker_pack(&sticker).await })
    };
    let shown = pack(&mut f);
    assert_eq!(
        (shown.title.as_str(), shown.installed),
        ("Winter Folk", false)
    );
    let picture = shown.cover.image.as_ref().unwrap();
    assert_eq!(picture.content_type, "image/svg+xml");
    assert!(picture.bytes.starts_with(b"<svg "));
    assert_eq!(listed(&mut f).len(), 3);

    f.demo
        .fail_next(Error::new(ErrorKind::Unreachable, "made up"));
    install(&mut f).unwrap_err();
    assert!(!pack(&mut f).installed);
    install(&mut f).unwrap();
    assert!(pack(&mut f).installed);
    assert_eq!(listed(&mut f)[3], "Winter Folk");

    let unknown = StickerContent {
        pack_id: "ff00".to_owned(),
        ..sent.clone()
    };
    let error = f
        .ask(|d| async move { d.sticker_pack(&unknown).await })
        .unwrap_err();
    assert_eq!(error.detail, "Sticker pack not found");
}

#[test]
fn files_are_read_from_their_messages() {
    let mut f = Fixture::new();
    let chat = f.chat("dm-ines");
    let read = |f: &mut Fixture, attachment: Attachment| {
        let chat = chat.clone();
        f.ask(|d| async move { d.attachment(&chat, &attachment, false).await })
    };
    let delivered: Vec<Attachment> = f.demo.world(|w| {
        let all = w.chats.values().flat_map(|c| &c.history);
        let emoji = all.filter_map(|m| m.custom_emoji.clone()).flatten();
        emoji.map(|e| e.attachment).collect()
    });
    assert_eq!(delivered.len(), 2);
    let pictures: Vec<Media> = delivered
        .into_iter()
        .map(|a| read(&mut f, a).unwrap())
        .collect();
    assert!(pictures.iter().all(|p| p.bytes.starts_with(b"\x89PNG")));
    assert_ne!(pictures[0], pictures[1]);
    let error = read(&mut f, Attachment::default()).unwrap_err();
    assert_eq!(error.detail, "Attachment not available");
}

#[test]
fn the_phone_finds_missing_files_after_a_while() {
    let mut f = Fixture::new();
    let chat = f.chat("dm-lucia");
    let target = MessageRef {
        author: "someone".into(),
        sent_at: 1_000,
    };
    let (there, of) = (chat, target.clone());
    f.ask(|d| async move { d.request_backfill(&there, &of, &["a".to_owned()]).await })
        .unwrap();
    let told = |f: &Fixture| {
        let events = f.events.take();
        let events = events.into_iter().map(|e| match e {
            Event::Backfill {
                target: of,
                status,
                ids,
            } => {
                assert_eq!((of, ids), (target.clone(), vec!["a".to_owned()]));
                format!("{status:?}")
            }
            other => panic!("{other:?}"),
        });
        events.collect::<Vec<_>>()
    };
    assert_eq!(told(&f), ["Pending"]);
    f.advance(1_499);
    assert!(told(&f).is_empty());
    f.advance(1);
    assert_eq!(told(&f), ["Ready"]);
}

#[test]
fn people_are_found_by_number_or_username() {
    let mut f = Fixture::new();
    let ines = f.person("ines");
    let number = f.demo.world(|w| w.contacts[&ines].number.clone().unwrap());
    let found = f.look_up(phone(&number));
    assert!(matches!(&found, Lookup::Found { id, name: Some(name), .. }
        if *id == ines && name == "Ines Okafor"));
    let stranger = f.look_up(phone("+12025550190"));
    assert_eq!(f.look_up(phone("+12025550190")), stranger);
    let named = f.look_up(RecipientQuery::Username("demo.42".to_owned()));
    assert!(matches!(
        named,
        Lookup::Found {
            username: Some(_),
            number: None,
            ..
        }
    ));
    let mine = f.demo.world(|w| w.contacts[&w.me].number.clone().unwrap());
    for unknown in ["+442071234567", "+120255501900", "+1202555019x", &mine] {
        assert_eq!(
            f.look_up(phone(unknown)),
            Lookup::NotRegistered,
            "{unknown}"
        );
    }
    for unknown in ["nobody.42", "demo.4", "demo.4x"] {
        let query = RecipientQuery::Username(unknown.to_owned());
        assert_eq!(f.look_up(query), Lookup::NotRegistered, "{unknown}");
    }
    f.demo.limit_lookups();
    assert_eq!(f.look_up(phone(&number)), Lookup::RateLimited);
}

#[test]
fn a_chat_with_someone_found_begins_with_the_first_message() {
    let mut f = Fixture::new();
    let Lookup::Found { id, .. } = f.look_up(phone("+12025550190")) else {
        panic!("found");
    };
    let chat = ConversationId::direct(&id);
    assert!(f.demo.world(|w| !w.chats.contains_key(&chat)));
    f.send(&chat, "hello").unwrap();
    assert_eq!(f.history(&chat).len(), 1);
    let heard = f.events.take();
    assert!(matches!(heard.as_slice(), [Event::ConversationUpdated(c)] if c.id == chat));
    let nobody = ConversationId::direct(&"nobody".into());
    assert_eq!(
        f.send(&nobody, "x").unwrap_err().detail,
        "Unknown conversation"
    );
}

#[test]
fn the_profile_is_what_was_entered() {
    let mut f = Fixture::new();
    let update = |about: &str, family: &str, avatar| ProfileUpdate {
        given_name: "June".to_owned(),
        family_name: family.to_owned(),
        about: about.to_owned(),
        about_emoji: String::new(),
        avatar,
    };
    let png = Media {
        content_type: "image/png".to_owned(),
        bytes: vec![7, 7].into(),
    };
    let first = update("Hello", "Hale", AvatarChange::Set(png));
    let me = f
        .ask(|d| async move { d.update_profile(first).await })
        .unwrap();
    assert_eq!(
        (me.name.as_str(), me.about.as_deref()),
        ("June Hale", Some("Hello"))
    );
    assert_eq!(me.about_emoji, None);
    assert!(me.avatar_url.is_some() && me.is_self);
    let second = update("", "", AvatarChange::Keep);
    let me = f
        .ask(|d| async move { d.update_profile(second).await })
        .unwrap();
    assert_eq!(
        (me.name.as_str(), me.about, me.profile_family_name),
        ("June", None, None)
    );
    assert!(me.avatar_url.is_some());
    let third = update("", "", AvatarChange::Remove);
    let me = f
        .ask(|d| async move { d.update_profile(third).await })
        .unwrap();
    assert_eq!(me.avatar_url, None);
    assert_eq!(f.ask(|d| async move { d.me().await }).unwrap(), me);
}

#[test]
fn reading_moves_the_mark_only_forward() {
    let mut f = Fixture::new();
    let chat = f.chat("orchard-eng");
    let read = |f: &mut Fixture, sent_at| {
        let (chat, seen) = (
            chat.clone(),
            MessageRef {
                author: "a".into(),
                sent_at,
            },
        );
        f.ask(|d| async move { d.mark_read(&chat, &[seen], false).await })
            .unwrap();
    };
    read(&mut f, NOW);
    read(&mut f, 5);
    assert_eq!(f.page(&chat, 1, None).read_up_to, Some(NOW));
}

#[test]
fn linking_again_waits_for_a_phone() {
    let mut f = Fixture::new();
    assert!(!f.demo.scan_code(true));
    let link = |f: &mut Fixture, then: &dyn Fn(&DemoBackend)| {
        let (demo, done) = (f.demo.clone(), Rc::new(RefCell::new(None)));
        let into = Rc::clone(&done);
        let work = async move {
            let linked = demo.finish_relink("", "").await;
            into.replace(Some(linked));
        };
        f.time.runtime.spawn(work).detach();
        f.time.settle();
        assert!(done.borrow().is_none());
        then(&f.demo);
        f.time.settle();
        done.take().unwrap()
    };
    let linked = link(&mut f, &|d| assert!(d.scan_code(true))).unwrap();
    assert_eq!(linked.account, f.me());
    let error = link(&mut f, &|d| assert!(d.scan_code(false))).unwrap_err();
    assert_eq!(error.kind, ErrorKind::WrongAccount);
    let demo = f.demo.clone();
    let task = f
        .time
        .runtime
        .spawn(async move { drop(demo.finish_relink("", "").await) });
    f.time.settle();
    drop(task);
    f.time.settle();
    assert!(!f.demo.scan_code(true));
}

#[test]
fn nothing_connects_before_a_phone_linked_the_account() {
    let phone = Phone::default();
    phone.set_lacking(Some(ErrorKind::NoAccount));
    let mut f = Fixture::offline(Options {
        phone: phone.clone(),
        ..Options::default()
    });
    assert!(f.demo.features().has(Feature::DeviceLinking));
    let error = f.ask(|d| async move { d.connect().await }).unwrap_err();
    assert_eq!(error.kind, ErrorKind::NoAccount);
    for (right_account, lacks) in [(false, true), (true, false)] {
        let demo = f.demo.clone();
        let work = async move { drop(demo.finish_link("", "").await) };
        f.time.runtime.spawn(work).detach();
        f.time.settle();
        assert!(phone.scan(right_account));
        f.time.settle();
        let connected = f.ask(|d| async move { d.connect().await });
        assert_eq!(connected.is_err(), lacks);
    }
}

#[test]
fn people_and_groups_can_have_pictures() {
    assert!(!Fixture::new().demo.features().has(Feature::Avatars));
    let mut f = Fixture::with(Options {
        faces: true,
        ..Options::default()
    });
    assert!(f.demo.features().has(Feature::Avatars));
    let person = |f: &Fixture, key: &str| f.demo.world(|w| w.people[key].clone());
    let group = AvatarRef::Group(f.chat("books"));
    let [ines, annika] = ["ines", "annika"].map(|key| AvatarRef::Contact(person(&f, key)));
    for (who, has) in [(&group, true), (&ines, true), (&annika, false)] {
        assert_eq!(f.demo.known_avatar(who), None);
        let asked = who.clone();
        let answer = f.ask(|d| async move { d.avatar(&asked).await }).unwrap();
        assert_eq!(answer.is_some(), has);
        assert_eq!(f.demo.known_avatar(who), Some(answer));
    }
    let has = |f: &Fixture, key: &str| f.demo.world(|w| w.contacts[&w.people[key]].has_avatar);
    assert!(has(&f, "ines") && !has(&f, "annika"));
}

#[test]
fn a_feature_can_be_taken_away() {
    let f = Fixture::new();
    assert!(f.demo.features().has(Feature::ReadSync));
    f.demo.set_feature(Feature::ReadSync, false);
    assert!(!f.demo.features().has(Feature::ReadSync));
    f.demo.set_feature(Feature::CatchingUpSignal, true);
    assert!(f.demo.features().has(Feature::CatchingUpSignal));
    assert_eq!(f.events.borrow().len(), 2);
}
