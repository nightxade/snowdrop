//! Forwarding: whom to, what goes and what stays behind, and what is said when some of it fails.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::rc::Rc;

use common::app::app_of;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, Media, SendResult};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::stores::session::{Backfill, BackfillStatus};
use snowdrop_core::stores::ui::Modal;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{Conversation, GroupPermission, GroupPermissions};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{
    Attachment, BodyRange, LinkPreview, MessageStatus, Quote, RangeKind, StickerContent, TextStyle,
};
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_history::From;
use snowdrop_view::forward::{Fetched, Forwarding, Listed, ListedChat, Step};
use snowdrop_view::{ANSWER_WITHIN, Files};

const NOW: Millis = 1_790_770_800_000;

type Change = Box<dyn FnOnce(&mut Message)>;

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    order: Rc<TitleOrder>,
}

fn walks() -> ConversationId {
    ConversationId::group("walks")
}

fn dm(who: &str) -> ConversationId {
    ConversationId::direct(&who.into())
}

fn contact(id: &str, name: &str) -> Contact {
    Contact {
        id: id.into(),
        name: name.to_owned(),
        color: "#000".to_owned(),
        ..Contact::default()
    }
}

fn picture(id: &str) -> Attachment {
    Attachment {
        id: id.to_owned(),
        content_type: "image/png".to_owned(),
        file_name: Some("photo.png".to_owned()),
        size: Some(2048),
        width: Some(8),
        height: Some(6),
        ..Attachment::default()
    }
}

fn some_bytes() -> Media {
    Media {
        content_type: "image/png".to_owned(),
        bytes: vec![1, 2, 3].into(),
    }
}

fn turtle() -> StickerContent {
    StickerContent {
        pack_id: "ab".to_owned(),
        sticker_id: 1,
        emoji: Some("🐢".to_owned()),
        url: None,
        backup_attachment: None,
    }
}

impl Here {
    /// Someone who writes in a group, chats with Bo, Cy and Di, and a contact without a chat, Eve.
    fn new() -> Self {
        let time = TestRuntime::starting_at(NOW);
        let features = [
            Feature::Attachments,
            Feature::AttachmentBackfill,
            Feature::MessageRequests,
        ];
        let (app, backend) = app_of(&time, &json!({ "spaces": {}, "rail": [] }), features);
        backend.attachment.always(Ok(Some(some_bytes())));
        let people = [
            ("me", "Sam Park"),
            ("bo", "Bo Lind"),
            ("cy", "Cy Marsh"),
            ("di", "Di Osei"),
            ("eve", "Eve Hart"),
        ];
        let people = people.map(|(id, name)| Contact {
            is_self: id == "me",
            number: (id == "di").then(|| "+12025550123".to_owned()),
            ..contact(id, name)
        });
        app.stores.contacts.update(|c| c.upsert_many(people));
        let members = vec!["me".into(), "bo".into(), "cy".into()];
        let chats = [
            Conversation::group(walks(), "Walks", members),
            Conversation::direct(&"me".into(), &"bo".into(), "Bo Lind"),
            Conversation::direct(&"me".into(), &"cy".into(), "Cy Marsh"),
            Conversation::direct(&"me".into(), &"di".into(), "Di Osei"),
        ];
        for (chat, ago) in chats.into_iter().zip(1..) {
            app.stores.local.update(|l| l.mark_accepted(&chat.id, 1));
            let chat = Conversation {
                last_activity_at: NOW - ago,
                ..chat
            };
            app.stores.conversations.update(|c| c.upsert(chat));
        }
        backend.take_asked();
        Self {
            time,
            app,
            backend,
            order: Rc::new(TitleOrder::new("en").unwrap()),
        }
    }

    fn add_group(&self, id: &str, title: &str, change: impl FnOnce(&mut Conversation)) {
        let members = vec!["me".into(), "bo".into()];
        let mut group = Conversation::group(ConversationId::group(id), title, members);
        change(&mut group);
        self.app
            .stores
            .local
            .update(|l| l.mark_accepted(&group.id, 1));
        self.app.stores.conversations.update(|c| c.upsert(group));
    }

    fn change_chat(&self, chat: &ConversationId, change: impl FnOnce(&mut Conversation)) {
        let stores = &self.app.stores;
        let mut changed = (**stores.conversations.get().get(chat).unwrap()).clone();
        change(&mut changed);
        stores.conversations.update(|c| c.upsert(changed));
    }

    /// Messages of Bo's in the group, as these make them.
    fn say(&self, change: Vec<Change>) -> Vec<MessageId> {
        let messages: Vec<_> = change
            .into_iter()
            .zip(1..)
            .map(|(change, at)| {
                let mut message = Message::new(walks(), "bo".into(), NOW - 1000 + i64::from(at));
                message.seq = Some(at.into());
                "worth keeping".clone_into(&mut message.body);
                change(&mut message);
                message
            })
            .collect();
        let ids = messages.iter().map(|m| m.id.clone()).collect();
        let store = &self.app.stores.messages;
        store.update(|m| m.replace_window(&walks(), messages, false, false));
        ids
    }

    fn forward(&self, ids: &[MessageId]) -> Option<Forwarding> {
        let modal = Modal::Forward {
            chat: walks(),
            messages: ids.to_vec(),
        };
        self.app.stores.ui.update(|ui| ui.open_modal(modal));
        let files = Files::new(Rc::clone(&self.app));
        Forwarding::new(&files, &self.order, &walks(), ids)
    }

    fn open(&self, change: impl FnOnce(&mut Message) + 'static) -> Forwarding {
        let ids = self.say(vec![Box::new(change)]);
        self.forward(&ids).unwrap()
    }

    /// What was sent, by the names of the chats.
    fn sent(&mut self) -> Vec<String> {
        self.time.settle();
        let asked = self.backend.take_asked();
        asked
            .into_iter()
            .filter(|one| one.starts_with("send "))
            .collect()
    }

    fn sent_to(&mut self) -> Vec<String> {
        let chats = [walks(), dm("bo"), dm("cy"), dm("di"), dm("eve")];
        let sent = self.sent();
        let to = |one: &String| {
            let chat = chats.iter().find(|c| one.contains(&format!("{c:?}")));
            chat.map_or_else(|| one.clone(), ToString::to_string)
        };
        let mut to: Vec<_> = sent.iter().map(to).collect();
        to.sort();
        to
    }

    /// What is in a chat, oldest first.
    fn stored(&mut self, chat: &ConversationId) -> Vec<Message> {
        let chat = chat.clone();
        let page = self
            .app
            .app()
            .archive
            .run(move |h| h.page(&chat, From::Newest, 10));
        self.time.block_on(page).unwrap()
    }

    fn toast(&self) -> Option<String> {
        let ui = self.app.stores.ui.get();
        ui.toasts().last().map(|toast| toast.message.clone())
    }

    fn is_open(&self) -> bool {
        self.app.stores.ui.get().modal().is_some()
    }

    /// How the next sends go.
    fn sends(&self, go: &[bool]) {
        for (goes, at) in go.iter().zip(1..) {
            self.backend.send.once(if *goes {
                Ok(SendResult {
                    sent_at: NOW + at,
                    ..SendResult::default()
                })
            } else {
                Err(Error::new(ErrorKind::Unreachable, "Not connected"))
            });
        }
    }
}

fn chats(list: &[Listed]) -> Vec<&ListedChat> {
    list.iter()
        .filter_map(|line| match line {
            Listed::Chat(chat) => Some(chat),
            Listed::Heading(_) => None,
        })
        .collect()
}

fn lines(list: &[Listed]) -> Vec<String> {
    let line = |line: &Listed| match line {
        Listed::Heading(text) => format!("# {text}"),
        Listed::Chat(chat) => format!("{} | {}", chat.title, chat.about),
    };
    list.iter().map(line).collect()
}

fn pick(forward: &Forwarding, chats: &[ConversationId]) {
    for chat in chats {
        forward.toggle(chat);
    }
}

fn picked(forward: &Forwarding) -> Vec<ConversationId> {
    let list = forward.list("");
    let picked = chats(&list).into_iter().filter(|chat| chat.picked);
    picked.map(|chat| chat.chat.clone()).collect()
}

// Whom to

#[test]
fn chats_come_first_then_archived_ones_then_contacts() {
    let here = Here::new();
    here.app
        .stores
        .local
        .update(|l| l.set_archived(&dm("bo"), true));
    let forward = here.open(|_| ());
    assert_eq!(
        lines(&forward.list("")),
        [
            "# Recent chats",
            "Walks | 3 members",
            "Cy Marsh | Direct message",
            "Di Osei | Direct message · +1 202 555 0123",
            "Bo Lind | Direct message · Archived",
            "# Contacts",
            "Note to Self | ",
            "Eve Hart | Contact",
        ]
    );
}

#[test]
fn a_chat_is_found_by_its_name_or_its_number() {
    let here = Here::new();
    let forward = here.open(|_| ());
    let found = forward.list(" mar ");
    assert_eq!(lines(&found), ["Cy Marsh | Direct message"]);
    assert_eq!(chats(&found)[0].marks, [3, 4, 5]);
    let di = ["Di Osei | Direct message · +1 202 555 0123"];
    assert_eq!(lines(&forward.list("202 555-01")), di);
    assert!(forward.list("55").is_empty());
    assert!(forward.list("zzz").is_empty());
    assert_eq!(Forwarding::nothing(" zzz "), "No chats match “zzz”.");
    assert_eq!(Forwarding::nothing(""), "No chats to forward to yet.");
}

#[test]
fn a_chat_nothing_can_be_sent_to_says_why_instead_of_being_picked() {
    let here = Here::new();
    here.add_group("gone", "Gone", |c| c.left = true);
    here.add_group("news", "News", |c| {
        c.admin_ids = vec!["bo".into()];
        c.permissions = Some(GroupPermissions {
            send_messages: GroupPermission::OnlyAdmins,
            ..GroupPermissions::default()
        });
    });
    let contacts = &here.app.stores.contacts;
    contacts.update(|c| {
        c.upsert(Contact {
            blocked: true,
            ..contact("bo", "Bo Lind")
        });
        c.upsert(Contact {
            unregistered: true,
            ..contact("cy", "Cy Marsh")
        });
    });
    let forward = here.open(|_| ());
    for (chat, title, why) in [
        (ConversationId::group("gone"), "Gone", "You left this group"),
        (
            ConversationId::group("news"),
            "News",
            "Only admins can send here",
        ),
        (dm("bo"), "Bo Lind", "Blocked"),
        (dm("cy"), "Cy Marsh", "No longer on Signal"),
    ] {
        assert_eq!(lines(&forward.list(title)), [format!("{title} | {why}")]);
        forward.toggle(&chat);
        assert_eq!(forward.view().notice, Some(format!("{title}: {why}.")));
    }
    assert!(picked(&forward).is_empty());
    forward.searched();
    assert_eq!(forward.view().notice, None);
}

#[test]
fn five_chats_at_most() {
    let here = Here::new();
    here.add_group("a", "A", |_| ());
    here.add_group("b", "B", |_| ());
    let forward = here.open(|_| ());
    let view = forward.view();
    assert_eq!((view.names, view.ready), (None, false));
    let five = [
        dm("bo"),
        dm("cy"),
        dm("di"),
        walks(),
        ConversationId::group("a"),
    ];
    pick(&forward, &five);
    forward.toggle(&ConversationId::group("b"));
    let view = forward.view();
    assert_eq!(view.notice.unwrap(), "You can forward to 5 chats at most.");
    assert_eq!(view.names.unwrap(), "Bo Lind, Cy Marsh and 3 more");
    assert_eq!(view.count, "5 of 5 chosen");
    // Taking one back makes room.
    forward.toggle(&dm("di"));
    forward.toggle(&ConversationId::group("b"));
    assert_eq!(picked(&forward).len(), 5);
    assert_eq!(forward.view().notice, None);
}

// What goes

fn ranges() -> Vec<BodyRange> {
    let range = |start, length, kind| BodyRange {
        start,
        length,
        kind,
    };
    vec![
        range(3, 1, RangeKind::Mention("cy".into())),
        range(19, 4, RangeKind::Style(TextStyle::Bold)),
    ]
}

#[test]
fn the_text_goes_with_its_styles_and_names_but_without_what_it_answered() {
    let mut here = Here::new();
    let forward = here.open(|m| {
        m.body = "hi \u{fffc} *this* is all bold".to_owned();
        m.ranges = ranges();
        m.quote = Some(Quote {
            author_id: "cy".into(),
            sent_at: 1,
            text: "quoted words".to_owned(),
            ranges: None,
            attachments: None,
            sticker: None,
        });
    });
    let view = forward.view();
    let message = &view.messages[0];
    assert_eq!(message.from, "Bo Lind");
    assert_eq!(message.plain, "hi @Cy Marsh *this* is all bold");
    assert_eq!(message.text, "hi @Cy Marsh \\*this\\* is all **bold**");
    pick(&forward, &[dm("di")]);
    assert!(forward.view().goes_on);
    forward.go_on();
    assert_eq!(forward.view().step, Step::Edit);
    let review = "Review the message, then send it to Di Osei.";
    assert_eq!(forward.view().description, review);
    forward.go_on();
    let sent = here.sent();
    assert_eq!(sent.len(), 1);
    // The words of a message are not in what is logged, so not in this either: they are asked of
    // the chat.
    assert_eq!(here.toast().unwrap(), "Forwarded to Di Osei");
    assert!(!here.is_open());
    let latest = here.stored(&dm("di")).pop().unwrap();
    assert_eq!(latest.body, "hi @Cy Marsh *this* is all bold");
    assert_eq!(latest.quote, None);
    assert_eq!(latest.ranges.len(), 1);
}

#[test]
fn a_changed_text_goes_to_every_chat() {
    let mut here = Here::new();
    let forward = here.open(|_| ());
    pick(&forward, &[dm("bo"), dm("cy")]);
    forward.go_on();
    forward.write(" ");
    let view = forward.view();
    assert_eq!(view.hint.unwrap(), "There is nothing left to send.");
    assert!(!view.ready);
    forward.go_on();
    assert!(here.sent().is_empty());
    here.sends(&[true, true]);
    forward.write("**really** worth it");
    // Back and forth, nothing is lost.
    forward.back();
    assert_eq!(picked(&forward).len(), 2);
    forward.go_on();
    assert_eq!(forward.view().messages[0].text, "**really** worth it");
    forward.go_on();
    assert_eq!(here.sent_to(), [dm("bo").to_string(), dm("cy").to_string()]);
    assert_eq!(here.toast().unwrap(), "Forwarded to 2 chats");
    let latest = here.stored(&dm("cy")).pop().unwrap();
    assert_eq!(latest.body, "really worth it");
}

#[test]
fn a_sticker_and_a_voice_note_go_as_they_are() {
    let mut here = Here::new();
    let forward = here.open(|m| {
        m.body = "ignored".to_owned();
        m.sticker = Some(turtle());
    });
    let message = forward.view().messages.swap_remove(0);
    assert_eq!(message.sticker.unwrap(), "Sticker 🐢");
    assert_eq!((message.plain.as_str(), message.editable), ("", false));
    pick(&forward, &[dm("bo")]);
    assert!(!forward.view().goes_on);
    forward.go_on();
    assert!(here.sent()[0].contains("Sticker"));

    let forward = here.open(|m| {
        m.body = String::new();
        m.attachments = vec![Attachment {
            content_type: "audio/aac".to_owned(),
            file_name: None,
            voice_note: true,
            ..picture("v1")
        }];
    });
    here.time.settle();
    let message = forward.view().messages.swap_remove(0);
    assert_eq!(message.files[0].name, "voice-message");
    assert!(!message.editable);
    pick(&forward, &[dm("bo")]);
    forward.go_on();
    let sent = here.sent().swap_remove(0);
    assert!(sent.contains("voice_note: true"), "{sent}");
    assert!(sent.contains("audio/aac"), "{sent}");
}

#[test]
fn the_card_of_a_link_goes_while_the_link_is_in_the_text() {
    let mut here = Here::new();
    let forward = here.open(|m| {
        m.body = "see https://example.org/a_b".to_owned();
        m.previews = Some(vec![LinkPreview {
            url: "https://example.org/a_b".to_owned(),
            title: Some("Example".to_owned()),
            description: None,
            image: Some(picture("card")),
        }]);
    });
    here.sends(&[true, true]);
    let card = || forward.view().messages[0].card.clone();
    assert_eq!(card().unwrap(), "Example");
    pick(&forward, &[dm("bo")]);
    forward.go_on();
    forward.write("no link");
    assert_eq!(card(), None);
    forward.write("again https://example.org/a_b");
    assert_eq!(card().unwrap(), "Example");
    forward.go_on();
    here.time.settle();
    let asked = here.backend.take_asked().join("\n");
    assert!(asked.contains("attachment card"), "{asked}");
    assert!(asked.contains("title: \"Example\""), "{asked}");
    assert!(asked.contains("Memory(3 bytes)"), "{asked}");

    let ids = [here
        .app
        .stores
        .messages
        .get()
        .window(&walks())
        .unwrap()
        .messages()[0]
        .id
        .clone()];
    let forward = here.forward(&ids).unwrap();
    pick(&forward, &[dm("cy")]);
    forward.leave_card_out(&ids[0]);
    assert_eq!(forward.view().messages[0].card, None);
    forward.go_on();
    forward.go_on();
    assert!(here.sent()[0].contains("preview: None"));
}

#[test]
fn several_go_in_the_order_of_the_chat_and_without_a_second_step() {
    let mut here = Here::new();
    let ids = here.say(vec![
        Box::new(|m| m.body = "one".to_owned()),
        Box::new(|m| m.body = "two".to_owned()),
    ]);
    let forward = here.forward(&[ids[1].clone(), ids[0].clone()]).unwrap();
    let view = forward.view();
    here.sends(&[true, true]);
    let texts: Vec<_> = view.messages.iter().map(|m| m.plain.as_str()).collect();
    assert_eq!(texts, ["one", "two"]);
    pick(&forward, &[dm("bo")]);
    assert!(!forward.view().goes_on);
    forward.go_on();
    assert_eq!(here.sent().len(), 2);
    assert_eq!(here.stored(&dm("bo")).pop().unwrap().body, "two");
}

#[test]
fn there_is_no_dialog_for_what_cannot_be_forwarded() {
    let here = Here::new();
    let ids = here.say(vec![Box::new(|m| m.view_once = true)]);
    assert!(here.forward(&ids).is_none());
}

// The files

#[test]
fn a_file_is_fetched_before_it_goes() {
    let mut here = Here::new();
    let answer = here.backend.attachment.held();
    let forward = here.open(|m| m.attachments = vec![picture("a1")]);
    let file = || forward.view().messages[0].files[0].clone();
    assert_eq!(file().says, "Downloading…");
    pick(&forward, &[dm("bo")]);
    // The next step does not wait for it. Sending does.
    forward.go_on();
    let view = forward.view();
    assert_eq!(
        view.hint.unwrap(),
        "Waiting for the attachments to download."
    );
    assert!(!view.ready);
    answer.send(Ok(Some(some_bytes()))).unwrap();
    here.time.settle();
    assert_eq!(
        (file().says.as_str(), file().state),
        ("2.0 KB", Fetched::Here)
    );
    assert!(forward.view().ready);
    here.backend.take_asked();
    forward.go_on();
    let sent = here.sent().swap_remove(0);
    assert!(sent.contains("photo.png"), "{sent}");
    assert!(sent.contains("Memory(3 bytes)"), "{sent}");
    assert!(sent.contains("size: Some((8, 6))"), "{sent}");
}

#[test]
fn a_file_that_does_not_come_can_be_tried_again_or_left_out() {
    let mut here = Here::new();
    let slow = Error::new(ErrorKind::Timeout, "x");
    here.backend.attachment.once(Err(slow.clone()));
    let forward = here.open(|m| m.attachments = vec![picture("a1")]);
    here.time.settle();
    let file = || forward.view().messages[0].files[0].clone();
    assert!(file().says.contains("took too long"));
    assert!(file().can_retry);
    pick(&forward, &[dm("bo")]);
    forward.go_on();
    let view = forward.view();
    let hint = "Remove the attachment that couldn’t be downloaded to go on.";
    assert_eq!((view.hint.as_deref(), view.ready), (Some(hint), false));
    here.backend.attachment.once(Err(slow));
    forward.retry(&file().key);
    here.time.settle();
    assert_eq!(file().state, Fetched::Failed);
    forward.retry(&file().key);
    here.time.settle();
    assert_eq!(file().state, Fetched::Here);
    forward.leave_out(&file().key);
    assert!(forward.view().messages[0].files.is_empty());
    forward.go_on();
    assert!(here.sent()[0].contains("files: []"));
}

#[test]
fn the_phone_is_asked_once_for_a_file_that_is_gone() {
    let mut here = Here::new();
    let gone = Error::new(ErrorKind::User, "Could not find attachment");
    here.backend.attachment.always(Err(gone));
    let forward = here.open(|m| m.attachments = vec![picture("a1")]);
    here.time.settle();
    let file = || forward.view().messages[0].files[0].clone();
    assert_eq!(file().says, "Getting it from your phone…");
    assert_eq!(file().state, Fetched::Coming);
    here.time.advance(ANSWER_WITHIN);
    here.time.settle();
    assert!(file().says.contains("didn't answer"), "{}", file().says);
    let asks = |here: &Here| {
        let asked = here.backend.take_asked();
        asked
            .iter()
            .filter(|one| one.starts_with("ask phone"))
            .count()
    };
    assert_eq!(asks(&here), 1);
    // Again, because the user says so.
    forward.retry(&file().key);
    here.time.settle();
    assert_eq!(asks(&here), 1);
    here.backend.attachment.always(Ok(Some(some_bytes())));
    let answer = Backfill {
        status: BackfillStatus::Ready,
        attachment_ids: vec!["a1".to_owned()],
    };
    let key = ("bo".into(), NOW - 999);
    let session = &here.app.stores.session;
    session.update(|s| s.backfills.insert(key, answer));
    here.time.settle();
    assert_eq!(file().state, Fetched::Here);
}

#[test]
fn a_file_too_large_is_named_and_nothing_goes() {
    let mut here = Here::new();
    let huge = Media {
        bytes: vec![0; 101 * 1024 * 1024].into(),
        ..some_bytes()
    };
    here.backend.attachment.always(Ok(Some(huge)));
    let forward = here.open(|m| m.attachments = vec![picture("a1")]);
    here.time.settle();
    pick(&forward, &[dm("bo")]);
    forward.go_on();
    forward.go_on();
    assert!(here.sent().is_empty());
    let failure = forward.view().failure.unwrap();
    assert!(failure.contains("photo.png"), "{failure}");
}

// When it fails

#[test]
fn what_failed_stays_picked_and_only_that_goes_again() {
    let mut here = Here::new();
    let forward = here.open(|_| ());
    pick(&forward, &[dm("bo"), dm("cy")]);
    forward.go_on();
    // One of the two is refused; which one is told by what is still picked.
    here.sends(&[false, true, true]);
    forward.go_on();
    assert_eq!(here.sent().len(), 2);
    assert!(here.is_open());
    assert_eq!(here.toast(), None);
    let left = picked(&forward);
    assert_eq!(left.len(), 1);
    let (ok, bad) = if left[0] == dm("bo") {
        ("Cy Marsh", "Bo Lind")
    } else {
        ("Bo Lind", "Cy Marsh")
    };
    let said = format!("Sent to {ok}. Couldn't send to {bad}: Couldn't send.");
    assert_eq!(forward.view().failure.unwrap(), said);
    let waiting = here.stored(&left[0]);
    assert_eq!(waiting[0].status, MessageStatus::Failed);
    forward.go_on();
    assert_eq!(here.sent_to(), [left[0].to_string()]);
    assert!(!here.is_open());
    // The failed one made way for it.
    let stored = here.stored(&left[0]);
    assert_eq!(stored[0].status, MessageStatus::Sent);
    assert_eq!(stored.len(), 1);
}

#[test]
fn another_try_adds_only_the_rest() {
    let mut here = Here::new();
    let ids = here.say(vec![
        Box::new(|m| m.body = "one".to_owned()),
        Box::new(|m| m.body = "two".to_owned()),
    ]);
    let forward = here.forward(&ids).unwrap();
    pick(&forward, &[dm("bo")]);
    here.sends(&[true, false]);
    forward.go_on();
    assert_eq!(here.sent().len(), 2);
    let failure = forward.view().failure.unwrap();
    assert_eq!(
        failure,
        "Couldn't send to Bo Lind: Couldn't send. Bo Lind has 1 of 2; Send will add only the rest."
    );
    forward.go_on();
    assert_eq!(here.sent().len(), 1);
    assert_eq!(here.toast().unwrap(), "Forwarded to Bo Lind");
}

#[test]
fn a_chat_that_was_left_meanwhile_is_skipped_and_named() {
    let mut here = Here::new();
    let forward = here.open(|m| m.sticker = Some(turtle()));
    pick(&forward, &[walks(), dm("bo")]);
    here.change_chat(&walks(), |c| c.left = true);
    assert!(forward.refresh());
    let view = forward.view();
    assert_eq!(view.names.unwrap(), "Walks (unavailable) and Bo Lind");
    assert_eq!(
        view.hint.unwrap(),
        "Walks: You left this group. It will be skipped."
    );
    forward.go_on();
    assert_eq!(here.sent_to(), [dm("bo").to_string()]);
    assert_eq!(
        here.toast().unwrap(),
        "Forwarded to Bo Lind. Not sent to Walks (You left this group)."
    );
}

#[test]
fn with_nothing_sent_at_all_the_dialog_stays() {
    let mut here = Here::new();
    let forward = here.open(|m| m.sticker = Some(turtle()));
    pick(&forward, &[walks()]);
    here.change_chat(&walks(), |c| c.left = true);
    forward.go_on();
    assert!(here.sent().is_empty());
    assert!(here.is_open());
    assert_eq!(
        forward.view().failure.unwrap(),
        "Couldn't send to Walks: You left this group."
    );
    // And one that can't be sent to can be taken back.
    forward.toggle(&walks());
    assert!(picked(&forward).is_empty());
}

#[test]
fn a_closed_dialog_still_says_what_failed() {
    let mut here = Here::new();
    let forward = here.open(|m| m.sticker = Some(turtle()));
    pick(&forward, &[dm("bo")]);
    here.sends(&[false]);
    forward.go_on();
    assert!(forward.view().sending);
    drop(forward);
    here.time.settle();
    assert_eq!(here.toast().unwrap(), "Couldn't forward to 1 chat");
}

// Who it begins with

#[test]
fn a_contact_gets_a_chat_which_is_not_opened() {
    let mut here = Here::new();
    let forward = here.open(|m| m.sticker = Some(turtle()));
    pick(&forward, &[dm("eve"), dm("me")]);
    forward.go_on();
    assert_eq!(here.sent().len(), 2);
    let stores = &here.app.stores;
    let conversations = stores.conversations.get();
    assert_eq!(conversations.get(&dm("eve")).unwrap().title, "Eve Hart");
    let own = conversations.get(&dm("me")).unwrap();
    assert_eq!(own.title, "Note to Self");
    assert_eq!(own.member_ids, ["me".into()]);
    assert_eq!(stores.ui.get().selected(), None);
}

#[test]
fn a_message_request_is_accepted_first() {
    let mut here = Here::new();
    here.app
        .stores
        .contacts
        .update(|c| c.upsert(contact("fay", "Fay Ito")));
    let request = Conversation::direct(&"me".into(), &"fay".into(), "Fay Ito");
    here.app.stores.conversations.update(|c| c.upsert(request));
    let forward = here.open(|m| m.sticker = Some(turtle()));
    let found = forward.list("fay");
    assert_eq!(
        lines(&found),
        ["Fay Ito | Direct message · Message request"]
    );
    pick(&forward, &[dm("fay")]);
    let hint = "Forwarding to a message request accepts it.";
    assert_eq!(forward.view().hint.unwrap(), hint);
    forward.go_on();
    here.time.settle();
    let asked = here.backend.take_asked();
    let at = |what: &str| asked.iter().position(|one| one.starts_with(what));
    assert!(at("answer ").unwrap() < at("send ").unwrap(), "{asked:?}");
}

// What it is about changes

#[test]
fn an_edit_shows_until_the_user_wrote_something_else() {
    let here = Here::new();
    let ids = here.say(vec![Box::new(|_| ())]);
    let forward = here.forward(&ids).unwrap();
    let change = |body: &str| {
        let messages = &here.app.stores.messages;
        messages.update(|m| m.update(&walks(), &ids[0], |m| m.body = body.to_owned()));
        assert!(forward.refresh());
        forward.view().messages[0].text.clone()
    };
    assert_eq!(change("fixed words"), "fixed words");
    forward.write("my own");
    assert_eq!(change("fixed again"), "my own");
}

#[test]
fn a_deleted_message_is_not_forwarded() {
    let here = Here::new();
    let ids = here.say(vec![Box::new(|_| ())]);
    let forward = here.forward(&ids).unwrap();
    let messages = &here.app.stores.messages;
    messages.update(|m| m.update(&walks(), &ids[0], |m| m.deleted = true));
    assert!(!forward.refresh());
    assert_eq!(here.toast().unwrap(), "This message was deleted");

    // One that expired is gone altogether.
    let ids = here.say(vec![Box::new(|_| ())]);
    let forward = here.forward(&ids).unwrap();
    messages.update(|m| m.remove(&walks(), &ids));
    assert!(!forward.refresh());
}

#[test]
fn a_message_that_is_only_out_of_sight_stays() {
    let here = Here::new();
    let ids = here.say(vec![Box::new(|_| ())]);
    let forward = here.forward(&ids).unwrap();
    here.app
        .stores
        .messages
        .update(|m| m.close_window(&walks()));
    assert!(forward.refresh());
    assert_eq!(forward.view().messages[0].plain, "worth keeping");
}
