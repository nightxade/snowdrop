//! What is offered for one message and what its dialogs say, as in the TypeScript
//! (`native/oracle`), and what choosing it does.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use common::app::app_of;
use serde::Deserialize;
use serde_json::{Value, json};
use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_app::messages::OnMessage;
use snowdrop_core::backend::Feature;
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::stores::ui::{DeleteFor, MessageDialog, Modal, Ui};
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{MessageStatus, PollContent, Reaction};
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_view::dialog::{Details, PollVotes, Question, answer};
use snowdrop_view::menu::{Choice, Entry, Glyph, Item, message_menu};
use snowdrop_view::{Answers, HoverBar, OpenChat, Poll, Stroke, ages_in, quick_delete};

/// 30 September 2026, 12:20 UTC.
const NOW: Millis = 1_790_770_800_000;

#[derive(Deserialize)]
struct Case {
    input: Run,
    output: Output,
}

#[derive(Deserialize)]
struct Run {
    chat: Conversation,
    contacts: Vec<Contact>,
    message: Message,
    used: Vec<String>,
    can: Can,
    clock24h: bool,
    receipts: bool,
}

#[allow(clippy::struct_excessive_bools, reason = "one for each feature")]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Can {
    pins: bool,
    admin_delete: bool,
    polls: bool,
    stickers: bool,
}

#[derive(Deserialize)]
struct Output {
    menu: Value,
    dialogs: Vec<Value>,
    votes: Option<Value>,
    poll: Option<Value>,
    /// The buttons over the message, and the ones while Ctrl and Shift are held.
    bar: Vec<String>,
    quick: Vec<String>,
}

/// The name lucide gives the icon.
fn icon(glyph: Glyph) -> String {
    match glyph {
        Glyph::SmilePlus => "FaceSlightlySmilingPlus".to_owned(),
        Glyph::Smile => "FaceSlightlySmiling".to_owned(),
        other => format!("{other:?}"),
    }
}

fn written(entry: &Entry) -> Value {
    match entry {
        Entry::Separator => Value::Null,
        Entry::Item(item) => {
            let flags = if item.danger { "danger" } else { "" };
            json!([item.label, item.icon.map(icon), flags, null])
        }
        Entry::Submenu(menu) => {
            let entries: Vec<_> = menu.entries.iter().map(written).collect();
            json!([menu.label, icon(menu.icon), "", entries])
        }
    }
}

fn question(app: &Snowdrop, modal: &Modal) -> Option<Value> {
    let question = Question::of(app, modal)?;
    let about = question.about.unwrap();
    let tip = "Tip: hold CtrlShift while deleting to skip this.";
    Some(json!({
        "title": question.title,
        "description": question.body,
        "about": about.author.into_iter().chain([about.text]).collect::<Vec<_>>(),
        "tip": about.can_skip.then_some(tip),
        "times": [],
        "groups": [],
        "buttons": ["Cancel", question.confirm],
        "focus": question.confirm,
    }))
}

fn details(app: &Snowdrop, chat: &ConversationId, id: &MessageId) -> Option<Value> {
    let details = Details::of(app, &dates(), chat, id)?;
    let mut groups: Vec<_> = details
        .people
        .iter()
        .map(|(title, people)| {
            let people = people
                .iter()
                .map(|person| json!([person.name, person.when]));
            json!([title, people.collect::<Vec<_>>()])
        })
        .collect();
    if !details.files.is_empty() {
        let files = details.files.iter();
        let files = files.map(|(name, kind)| match name {
            Some(name) => json!([name, kind]),
            None => json!([kind]),
        });
        groups.push(json!(["Files", files.collect::<Vec<_>>()]));
    }
    Some(json!({ "times": details.times, "groups": groups }))
}

fn dates() -> Rc<DateFormat> {
    Rc::new(DateFormat::new(jiff::tz::TimeZone::UTC, "en-GB").unwrap())
}

fn poll_of(app: &Rc<Snowdrop>, chat: &ConversationId, id: &MessageId) -> Option<Poll> {
    let open = OpenChat::new(app, dates(), chat.clone());
    open.message(id, true).unwrap().poll
}

/// The card, and what is sent for each option that is pressed.
fn poll(app: &Rc<Snowdrop>, chat: &ConversationId, id: &MessageId) -> Option<Value> {
    let poll = poll_of(app, chat, id)?;
    let closed = poll.answers == Answers::Closed;
    let options = poll.options.iter().map(|option| {
        let voted = if option.chosen && closed {
            "You voted. "
        } else {
            ""
        };
        json!({
            "text": option.text,
            "says": format!("{voted}{}{}", option.votes, option.stands()),
            "share": format!("{}%", option.share),
            "chosen": option.chosen,
        })
    });
    let pressed = poll.options.iter().enumerate();
    let pressed = pressed.filter(|_| poll.answers == Answers::Open);
    let sent = pressed.map(|(at, option)| poll.answer(at, !option.chosen));
    Some(json!({
        "question": poll.question,
        "status": poll.status,
        "options": options.collect::<Vec<_>>(),
        "boxes": match poll.answers {
            Answers::Open => "open",
            Answers::Soon => "closed",
            Answers::Closed => "none",
        },
        "sent": sent.collect::<Vec<_>>(),
        "votes": if poll.has_votes { "View votes" } else { "No votes" },
    }))
}

fn votes(app: &Snowdrop, chat: &ConversationId, id: &MessageId) -> Option<Value> {
    let votes = PollVotes::of(app, chat, id)?;
    let options = votes.options.iter().map(|option| {
        let leads = if option.leads { "Winning, " } else { "" };
        let count = option.count.as_ref();
        let people = option.voters.iter();
        json!([
            option.text,
            count.map(|count| format!("{leads}{count}")),
            people
                .map(|voter| [&voter.face.as_ref().unwrap().initials, &voter.name])
                .collect::<Vec<_>>(),
        ])
    });
    Some(json!({
        "title": "Poll details",
        "question": votes.question,
        "options": options.collect::<Vec<_>>(),
        "buttons": if votes.can_end { vec!["End poll"] } else { Vec::new() },
    }))
}

fn buttons(bar: &HoverBar, quick: bool) -> Vec<String> {
    let mut buttons: Vec<String> = bar.retry.iter().map(ToString::to_string).collect();
    if let Some(reactions) = &bar.reactions {
        buttons.extend(reactions.iter().map(|emoji| format!("React with {emoji}")));
        buttons.push("Add reaction".to_owned());
    }
    buttons.extend(bar.reply.then(|| "Reply".to_owned()));
    buttons.extend(bar.edit.then(|| "Edit".to_owned()));
    let last = match bar.delete.filter(|_| quick) {
        Some(DeleteFor::Me) => "Delete for me",
        Some(_) => "Delete for everyone",
        None => "More",
    };
    buttons.push(last.to_owned());
    buttons
}

#[test]
fn a_message_offers_and_says_what_it_does_in_the_typescript() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/message.json");
    let json = std::fs::read_to_string(file).unwrap();
    let cases: Vec<Case> = serde_json::from_str(&json).unwrap();
    assert!(!cases.is_empty());
    for (at, Case { input, output }) in cases.into_iter().enumerate() {
        let can = [
            (input.can.pins, Feature::Pins),
            (input.can.admin_delete, Feature::AdminDelete),
            (input.can.polls, Feature::Polls),
            (input.can.stickers, Feature::Stickers),
        ];
        let can = can.into_iter().filter(|(can, _)| *can).map(|(_, f)| f);
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_with(&time, can);
        let (chat, id) = (input.chat.id.clone(), input.message.id.clone());
        app.stores
            .contacts
            .update(|c| c.upsert_many(input.contacts));
        app.stores.conversations.update(|c| c.upsert(input.chat));
        app.stores.local.update(|local| {
            for emoji in &input.used {
                local.note_reaction_used(emoji);
            }
        });
        app.stores.settings.update(|settings| {
            settings.appearance.clock24h = input.clock24h;
            settings.behaviour.show_read_receipts = input.receipts;
        });
        let messages = &app.stores.messages;
        messages.update(|m| m.replace_window(&chat, vec![input.message], false, false));

        let menu: Vec<_> = message_menu(&app, &chat, &id).iter().map(written).collect();
        assert_eq!(json!(menu), output.menu, "case {at}, menu");
        for (held, expected) in [(false, output.bar), (true, output.quick)] {
            let bar = HoverBar::of(&app, &chat, &id).unwrap();
            assert_eq!(buttons(&bar, held), expected, "case {at}, bar");
        }
        let dialogs = [
            MessageDialog::Delete(DeleteFor::Me),
            MessageDialog::Delete(DeleteFor::Everyone),
            MessageDialog::Delete(DeleteFor::EveryoneAsAdmin),
            MessageDialog::Pin(true),
            MessageDialog::Pin(false),
            MessageDialog::EndPoll,
            MessageDialog::Details,
        ];
        for (n, (dialog, expected)) in dialogs.into_iter().zip(output.dialogs).enumerate() {
            let place = format!("case {at}, dialog {n}");
            if dialog == MessageDialog::Details {
                let expected = (!expected.is_null())
                    .then(|| json!({ "times": expected["times"], "groups": expected["groups"] }));
                assert_eq!(details(&app, &chat, &id), expected, "{place}");
                continue;
            }
            let modal = Modal::Message {
                chat: chat.clone(),
                message: id.clone(),
                dialog,
            };
            let expected = (!expected.is_null()).then_some(expected);
            assert_eq!(question(&app, &modal), expected, "{place}");
        }
        assert_eq!(poll(&app, &chat, &id), output.poll, "case {at}, poll");
        assert_eq!(votes(&app, &chat, &id), output.votes, "case {at}, votes");
    }
}

fn app_with(
    time: &TestRuntime,
    can: impl IntoIterator<Item = Feature>,
) -> (Rc<Snowdrop>, Rc<FakeBackend>) {
    let spaces = json!({ "spaces": {}, "order": [], "assignments": {} });
    app_of(time, &spaces, can)
}

// What choosing does

struct Chat {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    id: ConversationId,
}

impl Chat {
    fn new() -> Self {
        let time = TestRuntime::starting_at(NOW);
        let (app, backend) = app_with(&time, [Feature::Pins, Feature::Polls]);
        let id = ConversationId::group("walks");
        let members = vec!["me".into(), "bo".into()];
        let group = Conversation::group(id.clone(), "Walks", members);
        app.stores.conversations.update(|c| c.upsert(group));
        app.stores.local.update(|l| l.mark_accepted(&id, 1));
        backend.take_asked();
        Self {
            time,
            app,
            backend,
            id,
        }
    }

    fn message(&self, who: &str) -> Message {
        Message {
            body: "hello".to_owned(),
            seq: Some(1.into()),
            ..Message::new(self.id.clone(), who.into(), NOW - 60_000)
        }
    }

    fn show(&self, message: Message) -> MessageId {
        let id = message.id.clone();
        let messages = &self.app.stores.messages;
        messages.update(|m| m.replace_window(&self.id, vec![message], false, false));
        id
    }

    fn item(&self, message: &MessageId, path: &[&str]) -> Item {
        let mut entries = message_menu(&self.app, &self.id, message);
        for label in path {
            let found = entries.into_iter().find_map(|entry| match entry {
                Entry::Item(item) if item.label == *label => Some(Ok(item)),
                Entry::Submenu(menu) if menu.label == *label => Some(Err(menu.entries)),
                _ => None,
            });
            match found.unwrap_or_else(|| panic!("no {label}")) {
                Ok(item) => return item,
                Err(inside) => entries = inside,
            }
        }
        panic!("{path:?} is a menu")
    }

    fn choose(&mut self, message: &MessageId, path: &[&str]) {
        match self.item(message, path).choice {
            Choice::Act(action) => self.app.act(action),
            other => panic!("{other:?} is for the window"),
        }
        self.time.settle();
    }

    /// Confirms the dialog that is open.
    fn confirm(&mut self) {
        let modal = self.app.stores.ui.get().modal().cloned().unwrap();
        assert!(Question::of(&self.app, &modal).is_some());
        self.app.stores.ui.update(Ui::close_modal);
        let app = Rc::clone(&self.app);
        self.time.block_on(answer(app, modal, Vec::new())).unwrap();
        self.time.settle();
    }

    fn toasts(&self) -> Vec<String> {
        let ui = self.app.stores.ui.get();
        ui.toasts()
            .iter()
            .map(|toast| toast.message.clone())
            .collect()
    }

    fn now(&self, id: &MessageId) -> Rc<Message> {
        self.app.message(&self.id, id).unwrap()
    }
}

#[test]
fn a_reaction_goes_out_and_the_same_one_again_takes_it_back() {
    let mut chat = Chat::new();
    let id = chat.show(chat.message("bo"));
    let react = ["Add reaction", "👍"];
    chat.choose(&id, &react);
    let ours = |chat: &Chat| -> Vec<String> {
        let message = chat.now(&id);
        message.reactions.iter().map(|r| r.emoji.clone()).collect()
    };
    assert_eq!(ours(&chat), ["👍"]);
    chat.choose(&id, &react);
    assert!(ours(&chat).is_empty());
    assert_eq!(chat.backend.take_asked().len(), 2);
    assert!(chat.toasts().is_empty());
}

#[test]
fn a_vote_shows_at_once_and_goes_again_when_it_is_not_sent() {
    let mut chat = Chat::new();
    let id = chat.show(Message {
        poll: Some(PollContent {
            question: "Where to?".to_owned(),
            options: vec!["Sea".to_owned(), "Hills".to_owned()],
            allow_multiple: false,
            ended: false,
            ended_at: None,
            votes: Vec::new(),
        }),
        ..chat.message("bo")
    });
    let chosen = |chat: &Chat| -> Vec<bool> {
        let poll = poll_of(&chat.app, &chat.id, &id).unwrap();
        poll.options.iter().map(|option| option.chosen).collect()
    };
    let vote = |chat: &Chat, option| {
        let answer = poll_of(&chat.app, &chat.id, &id).unwrap();
        let answer = OnMessage::Vote(answer.answer(option, true));
        let (chat_id, id) = (chat.id.clone(), id.clone());
        chat.app.act(Action::Message(chat_id, id, answer));
    };
    vote(&chat, 1);
    chat.time.settle();
    assert_eq!(chosen(&chat), [false, true]);
    assert!(chat.toasts().is_empty());

    let down = Error::new(ErrorKind::Unreachable, "down");
    chat.backend.vote_poll.once(Err(down));
    vote(&chat, 0);
    chat.time.settle();
    assert_eq!(chosen(&chat), [false, true]);
    assert_eq!(chat.toasts(), ["Couldn't send your vote"]);
}

#[test]
fn a_reaction_that_does_not_go_out_says_so() {
    let mut chat = Chat::new();
    let id = chat.show(Message {
        reactions: vec![Reaction {
            emoji: "🎉".to_owned(),
            author_id: "me".into(),
            at: 1,
        }],
        ..chat.message("bo")
    });
    let local = &chat.app.stores.local;
    local.update(|local| local.note_reaction_used("🎉"));
    let down = || Err(Error::new(ErrorKind::Unreachable, "down"));
    chat.backend.react.once(down());
    chat.choose(&id, &["Add reaction", "👍"]);
    chat.backend.react.once(down());
    chat.choose(&id, &["Add reaction", "🎉"]);
    let told = [
        "Couldn't send your reaction",
        "Couldn't remove your reaction",
    ];
    assert_eq!(chat.toasts(), told);
    assert_eq!(chat.now(&id).reactions[0].emoji, "🎉");
}

#[test]
fn a_reaction_counts_only_when_nobody_put_that_emoji_there_before() {
    let mut chat = Chat::new();
    let by = |author: &str, emoji: &str| Reaction {
        emoji: emoji.to_owned(),
        author_id: author.into(),
        at: 1,
    };
    let id = chat.show(Message {
        reactions: vec![by("bo", "😅"), by("me", "🎉")],
        ..chat.message("bo")
    });
    let quick = |chat: &Chat| {
        let local = chat.app.stores.local.get();
        local.quick_reactions().join(" ")
    };
    let react = |emoji: &str| {
        let what = OnMessage::React(emoji.to_owned());
        chat.app
            .act(Action::Message(chat.id.clone(), id.clone(), what));
    };
    // Joining another's, and taking one back.
    react("😅");
    react("🎉");
    chat.time.settle();
    assert_eq!(quick(&chat), "👍 ❤️ 😂");
    react("😮");
    chat.time.settle();
    assert_eq!(quick(&chat), "😮 👍 ❤️");
}

#[test]
fn a_pin_and_a_deletion_ask_first() {
    let mut chat = Chat::new();
    let id = chat.show(chat.message("me"));
    chat.choose(&id, &["Pin message"]);
    assert!(chat.backend.take_asked().is_empty());
    chat.confirm();
    assert_eq!(chat.now(&id).pinned, Some(true));
    assert_eq!(chat.toasts(), ["Message pinned"]);
    chat.choose(&id, &["Unpin message"]);
    chat.confirm();
    assert_eq!(chat.toasts(), ["Message pinned", "Message unpinned"]);
    chat.choose(&id, &["Delete for everyone"]);
    assert!(!chat.now(&id).deleted);
    chat.confirm();
    assert!(chat.now(&id).deleted);
    chat.choose(&id, &["Delete for me"]);
    chat.confirm();
    assert!(chat.app.message(&chat.id, &id).is_none());
}

#[test]
fn a_question_goes_when_there_is_nothing_left_to_ask() {
    let mut chat = Chat::new();
    let id = chat.show(chat.message("me"));
    chat.choose(&id, &["Delete for everyone"]);
    let modal = chat.app.stores.ui.get().modal().cloned().unwrap();
    assert!(Question::of(&chat.app, &modal).is_some());
    chat.app.stores.conversations.update(|c| {
        let mut group = (**c.get(&chat.id).unwrap()).clone();
        group.left = true;
        c.upsert(group);
    });
    assert!(Question::of(&chat.app, &modal).is_none());
}

#[test]
fn a_dialog_follows_its_message_from_sending_to_sent() {
    let chat = Chat::new();
    let sent = Message {
        nonce: Some("n1".to_owned()),
        ..chat.message("me")
    };
    let id = chat.show(Message {
        id: MessageId::pending("n1"),
        status: MessageStatus::Pending,
        seq: None,
        ..sent.clone()
    });
    let modal = Modal::Message {
        chat: chat.id.clone(),
        message: id,
        dialog: MessageDialog::Delete(DeleteFor::Me),
    };
    assert!(Question::of(&chat.app, &modal).is_some());
    let messages = &chat.app.stores.messages;
    messages.update(|m| m.reconcile(&chat.id, "n1", sent));
    assert!(Question::of(&chat.app, &modal).is_some());
}

#[test]
fn replying_and_editing_are_for_the_composer() {
    let mut chat = Chat::new();
    let id = chat.show(chat.message("me"));
    chat.choose(&id, &["Reply"]);
    chat.choose(&id, &["Edit message"]);
    let ui = chat.app.stores.ui.get();
    assert_eq!(ui.reply(&chat.id).unwrap().to, id);
    assert_eq!(ui.editing().unwrap().message, id);
}

#[test]
fn an_edit_that_came_too_late_says_why() {
    let mut chat = Chat::new();
    let id = chat.show(chat.message("me"));
    // The menu stays open past the time in which it may be edited.
    let edit = chat.item(&id, &["Edit message"]);
    chat.time.advance(Duration::from_secs(24 * 60 * 60));
    let Choice::Act(action) = edit.choice else {
        panic!("it does something");
    };
    chat.app.act(action);
    assert!(chat.app.stores.ui.get().editing().is_none());
    let told = ["Messages can only be edited for 24 hours."];
    assert_eq!(chat.toasts(), told);
}

#[test]
fn one_key_does_what_the_message_lets_be_done() {
    let chat = Chat::new();
    let press = |id: &MessageId, stroke: Stroke| match stroke.choice(&chat.app, &chat.id, id) {
        Some(Choice::Act(action)) => {
            chat.app.act(action);
            true
        }
        Some(_) => true,
        None => false,
    };
    let own = chat.show(chat.message("me"));
    assert!(press(&own, Stroke::Reply) && press(&own, Stroke::Edit) && press(&own, Stroke::React));
    assert_eq!(chat.app.stores.ui.get().reply(&chat.id).unwrap().to, own);
    assert!(press(&own, Stroke::Delete));
    let asked = chat.app.stores.ui.get().modal().cloned();
    let asks = MessageDialog::Delete(DeleteFor::Everyone);
    assert!(matches!(asked, Some(Modal::Message { dialog, .. }) if dialog == asks));
    let whom = quick_delete(&chat.app, &chat.id, &own);
    assert_eq!(whom, Some(DeleteFor::Everyone));

    // Someone else's: it can be deleted here only, and not edited.
    let theirs = chat.show(chat.message("bo"));
    assert!(!press(&theirs, Stroke::Edit));
    let whom = quick_delete(&chat.app, &chat.id, &theirs);
    assert_eq!(whom, Some(DeleteFor::Me));
    assert!(press(&theirs, Stroke::Forward));

    let deleted = chat.show(Message {
        deleted: true,
        ..chat.message("me")
    });
    for stroke in [Stroke::Reply, Stroke::React, Stroke::Forward] {
        assert!(!press(&deleted, stroke), "{stroke:?}");
    }
}

#[test]
fn a_message_being_edited_has_no_bar() {
    let mut chat = Chat::new();
    let id = chat.show(chat.message("me"));
    assert!(HoverBar::of(&chat.app, &chat.id, &id).is_some());
    chat.choose(&id, &["Edit message"]);
    assert!(HoverBar::of(&chat.app, &chat.id, &id).is_none());
}

#[test]
fn what_can_be_done_with_ones_own_message_shrinks_once_it_is_a_day_old() {
    let mut chat = Chat::new();
    let id = chat.show(chat.message("me"));
    let left = ages_in(&chat.app, &chat.id, &id).unwrap();
    // At a day exactly, a delete still counts and an edit no longer does.
    chat.time.advance(left - Duration::from_millis(2));
    let before = HoverBar::of(&chat.app, &chat.id, &id).unwrap();
    assert_eq!(
        (before.edit, before.delete),
        (true, Some(DeleteFor::Everyone))
    );
    chat.time.advance(Duration::from_millis(2));
    let after = HoverBar::of(&chat.app, &chat.id, &id).unwrap();
    assert_eq!((after.edit, after.delete), (false, Some(DeleteFor::Me)));
    assert_eq!(ages_in(&chat.app, &chat.id, &id), None);

    let theirs = chat.show(chat.message("bo"));
    assert_eq!(ages_in(&chat.app, &chat.id, &theirs), None);
}
