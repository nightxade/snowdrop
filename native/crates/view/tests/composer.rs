//! The composer of a chat: drafts, answers, and what comes back when a message can't be sent.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::app::app_of;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_app::messages::OnMessage;
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_view::Foot;
use snowdrop_view::compose::{Composer, Edit, Escaped, Suggestion};

const NOW: Millis = 1_790_770_800_000;

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    chat: ConversationId,
}

impl Here {
    fn new() -> Self {
        let time = TestRuntime::starting_at(NOW);
        let spaces = json!({ "spaces": {}, "order": [], "assignments": {} });
        let (app, backend) = app_of(&time, &spaces, []);
        let chat = ConversationId::group("g1");
        let members = ["me", "bo", "sam", "sam2"].map(Into::into).to_vec();
        let group = Conversation::group(chat.clone(), "Walks", members);
        app.stores.conversations.update(|c| c.upsert(group));
        app.stores.local.update(|l| l.mark_accepted(&chat, 1));
        let people = [("bo", "Bo"), ("sam", "Sam"), ("sam2", "Sam")].map(|(id, name)| Contact {
            number: Some(format!("+1202555{:0>4}", id.len())),
            id: id.into(),
            name: name.to_owned(),
            ..Contact::default()
        });
        app.stores.contacts.update(|c| c.upsert_many(people));
        Self {
            time,
            app,
            backend,
            chat,
        }
    }

    fn composer(&self) -> Composer {
        let order = Rc::new(TitleOrder::new("en").unwrap());
        Composer::new(&self.app, self.chat.clone(), order)
    }

    /// Someone wrote this.
    fn wrote(&self, who: &str, body: &str, ago: Millis) -> MessageId {
        let mut message = Message::new(self.chat.clone(), who.into(), NOW - ago);
        body.clone_into(&mut message.body);
        let id = message.id.clone();
        let messages = &self.app.stores.messages;
        messages.update(|m| m.append_live(message));
        id
    }

    fn open_window(&self) {
        let messages = &self.app.stores.messages;
        messages.update(|m| m.replace_window(&self.chat, Vec::new(), false, false));
    }

    fn answer(&self, id: &MessageId) {
        let action = Action::Message(self.chat.clone(), id.clone(), OnMessage::Reply);
        self.app.act(action);
    }

    fn draft(&self) -> String {
        self.app.stores.local.get().draft(&self.chat).to_owned()
    }

    /// The texts in the chat that were written here.
    fn shown(&self) -> Vec<Rc<Message>> {
        let messages = self.app.stores.messages.get();
        let window = messages.window(&self.chat).unwrap();
        let mine = window
            .messages()
            .iter()
            .filter(|m| m.author_id == "me".into());
        mine.cloned().collect()
    }
}

/// Types at the end.
fn types(composer: &Composer, text: &str) {
    composer.writing.edit(Edit {
        at: composer.writing.text().len(),
        removed: 0,
        inserted: text,
        brings_back: false,
    });
    composer
        .writing
        .caret_at(Some(composer.writing.text().len()));
}

/// Takes what is offered first, as the text field would.
fn takes(composer: &Composer, item: usize) {
    composer.writing.take(item, |place, with| {
        composer.writing.edit(Edit {
            at: place.start,
            removed: place.len(),
            inserted: with,
            brings_back: false,
        });
    });
}

#[test]
fn a_message_is_sent_without_the_blanks_around_it() {
    let mut here = Here::new();
    here.open_window();
    let composer = here.composer();
    let replaced = Rc::new(Cell::new(0));
    let count = Rc::clone(&replaced);
    let _watching = composer
        .writing
        .replaced
        .subscribe(move |()| count.set(count.get() + 1));
    types(&composer, "  \n ");
    composer.send();
    assert_eq!(replaced.get(), 0, "blanks are nothing to send");
    types(&composer, "hello \n\n");
    assert_eq!(here.draft(), "  \n hello \n\n");
    composer.send();
    assert_eq!(
        (composer.writing.text().as_str(), here.draft().as_str()),
        ("", "")
    );
    assert_eq!(replaced.get(), 1);
    here.time.settle();
    let shown = here.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].body, "hello");
}

#[test]
fn someone_picked_from_the_list_is_mentioned_and_someone_typed_is_not() {
    let mut here = Here::new();
    here.open_window();
    let composer = here.composer();
    types(&composer, "@Bo and @b");
    let offered = composer.writing.offered().unwrap();
    assert_eq!(offered.title(), "Members");
    takes(&composer, 0);
    assert_eq!(composer.writing.text(), "@Bo and @Bo ");
    // Opened anew, the draft still knows which of them was picked.
    drop(composer);
    let composer = here.composer();
    composer.send();
    here.time.settle();
    let sent = here.shown().remove(0);
    assert_eq!(sent.body, "@Bo and \u{fffc}");
    assert_eq!(sent.ranges.len(), 1);
}

#[test]
fn two_people_of_one_name_can_be_told_apart() {
    let here = Here::new();
    let composer = here.composer();
    types(&composer, "@");
    let offered = composer.writing.offered().unwrap();
    let labels = offered.items.iter().map(|item| match item {
        Suggestion::Person { label, .. } => label.as_str(),
        _ => "",
    });
    let labels: Vec<_> = labels.collect();
    assert_eq!(labels, ["@Bo", "@Sam (0003)", "@Sam (0004)"]);
}

#[test]
fn the_arrows_go_around_and_escape_ends_it_until_something_else_is_typed() {
    let here = Here::new();
    let composer = here.composer();
    types(&composer, "@");
    composer.writing.go(false);
    assert_eq!(composer.writing.offered().unwrap().active, 2);
    composer.writing.go(true);
    assert_eq!(composer.writing.offered().unwrap().active, 0);
    composer.writing.go(true);
    // The caret did not move: the choice stands.
    composer.writing.caret_at(Some(1));
    assert_eq!(composer.writing.offered().unwrap().active, 1);
    types(&composer, "s");
    assert_eq!(composer.writing.offered().unwrap().active, 0);
    composer.writing.dismiss();
    types(&composer, "a");
    assert_eq!(composer.writing.offered(), None);
    types(&composer, " :smile");
    assert_eq!(
        composer.writing.offered().unwrap().title(),
        "Emoji matching"
    );
    composer.writing.caret_at(None);
    assert_eq!(composer.writing.offered(), None);
}

#[test]
fn an_answer_goes_with_the_message_and_is_given_up_when_what_it_answers_is_deleted() {
    let mut here = Here::new();
    here.open_window();
    let question = here.wrote("bo", "when?", 5_000);
    let composer = here.composer();
    here.answer(&question);
    let answers = composer.around.get().answers.clone();
    assert_eq!(answers.unwrap().name, "Bo");
    types(&composer, "at 7");
    composer.send();
    here.time.settle();
    assert!(composer.around.get().answers.is_none());
    let sent = here.shown().remove(0);
    assert_eq!(sent.quote.as_ref().unwrap().text, "when?");

    let other = here.wrote("bo", "where?", 4_000);
    here.answer(&other);
    types(&composer, "here");
    let messages = &here.app.stores.messages;
    messages.update(|m| m.remove(&here.chat, &[other]));
    assert!(composer.around.get().answers.is_none());
    assert_eq!(composer.writing.text(), "here");
}

#[test]
fn an_answer_is_kept_when_its_message_only_leaves_the_loaded_part() {
    let mut here = Here::new();
    here.open_window();
    let question = here.wrote("bo", "when?", 5_000);
    let composer = here.composer();
    here.answer(&question);
    here.open_window();
    assert_eq!(composer.around.get().answers.as_ref().unwrap().name, "Bo");
    types(&composer, "at 7");
    composer.send();
    here.time.settle();
    assert_eq!(here.shown()[0].quote.as_ref().unwrap().text, "when?");
}

/// Too long for a message, which is refused before there is one.
fn too_long() -> String {
    "x".repeat(300_000)
}

#[test]
fn what_can_not_be_sent_comes_back_with_its_answer_and_says_why() {
    let mut here = Here::new();
    here.open_window();
    let question = here.wrote("bo", "when?", 5_000);
    let composer = here.composer();
    here.answer(&question);
    types(&composer, &too_long());
    composer.send();
    assert_eq!(composer.writing.text(), "");
    here.time.settle();
    assert_eq!(composer.writing.text().len(), 300_000);
    let around = composer.around.get().clone();
    assert_eq!(around.answers.unwrap().name, "Bo");
    assert_eq!(around.error.unwrap(), "This message is too long to send.");
    types(&composer, "y");
    assert!(composer.around.get().error.is_none());
}

#[test]
fn nothing_newer_is_written_over_by_what_comes_back() {
    let mut here = Here::new();
    here.open_window();
    let composer = here.composer();
    types(&composer, &too_long());
    composer.send();
    types(&composer, "newer");
    here.time.settle();
    assert_eq!(composer.writing.text(), "newer");

    // It comes back into a composer that was opened meanwhile.
    types(&composer, &too_long());
    composer.send();
    drop(composer);
    let composer = here.composer();
    assert_eq!(composer.writing.text(), "");
    here.time.settle();
    assert!(composer.writing.text().len() > 300_000);
}

#[test]
fn a_message_that_failed_stays_in_the_chat_and_not_in_the_composer() {
    let mut here = Here::new();
    here.open_window();
    let down = Error::new(ErrorKind::SendFailed, "down");
    here.backend.send.always(Err(down));
    let composer = here.composer();
    types(&composer, "hello");
    composer.send();
    here.time.settle();
    assert_eq!(composer.writing.text(), "");
    assert_eq!(here.shown().len(), 1);
    assert!(composer.around.get().error.is_none());
}

#[test]
fn escape_takes_back_one_thing_at_a_time() {
    let here = Here::new();
    here.open_window();
    let question = here.wrote("bo", "when?", 5_000);
    let composer = here.composer();
    here.answer(&question);
    here.app
        .stores
        .local
        .update(|l| l.set_marked_unread(&here.chat, true));
    assert_eq!(composer.escape(), Escaped::Answer);
    types(&composer, "x");
    assert_eq!(composer.escape(), Escaped::Nothing);
    composer.writing.edit(Edit {
        at: 0,
        removed: 1,
        inserted: "",
        brings_back: false,
    });
    assert_eq!(composer.escape(), Escaped::Read);
    here.app
        .stores
        .local
        .update(|l| l.set_marked_unread(&here.chat, false));
    assert_eq!(composer.escape(), Escaped::Nothing);
}

#[test]
fn the_newest_message_that_can_be_edited_is_opened_from_an_empty_composer() {
    let here = Here::new();
    here.open_window();
    let day = 24 * 60 * 60 * 1000;
    here.wrote("me", "too old", 3 * day);
    let composer = here.composer();
    assert_eq!(composer.edit_last(), None);
    let mine = here.wrote("me", "mine", 9_000);
    here.wrote("bo", "theirs", 8_000);
    types(&composer, "x");
    assert_eq!(composer.edit_last(), None);
    here.app
        .stores
        .local
        .update(|l| l.set_draft(&here.chat, ""));
    let composer = here.composer();
    assert_eq!(composer.edit_last(), Some(mine.clone()));
    assert_eq!(here.app.stores.ui.get().editing().unwrap().message, mine);
}

#[test]
fn who_is_typing_is_said() {
    let here = Here::new();
    let composer = here.composer();
    assert_eq!(composer.around.get().placeholder, "Message #Walks");
    let typing = |who: &str, on| {
        let typing = &here.app.stores.typing;
        typing.update(|t| t.set(&here.chat, &who.into(), on, NOW));
    };
    typing("me", true);
    assert_eq!(composer.around.get().typing, None);
    typing("bo", true);
    typing("sam", true);
    let said = composer.around.get().typing.clone().unwrap();
    assert_eq!(said, "Bo and Sam are typing…");
}

#[test]
fn a_group_that_was_left_has_no_composer() {
    let here = Here::new();
    let (foot, _watching) = Foot::follow(&here.app, &here.chat);
    assert_eq!(*foot.get(), Some(Foot::Composer));
    let group = here.app.stores.conversations.get().get(&here.chat).cloned();
    let group = group.unwrap().as_ref().clone();
    let left = Conversation {
        left: true,
        ..group.clone()
    };
    here.app.stores.conversations.update(|c| c.upsert(left));
    assert_eq!(*foot.get(), Some(Foot::Left));
    let blocked = Conversation {
        blocked: true,
        ..group
    };
    here.app.stores.conversations.update(|c| c.upsert(blocked));
    let now = foot.get().clone();
    let Some(Foot::Request(request)) = now else {
        panic!("it is blocked");
    };
    assert!(request.blocked);
    assert_eq!(request.detail.unwrap(), "Group · 4 members");
}

#[test]
fn after_two_mentions_a_third_is_offered() {
    let here = Here::new();
    let composer = here.composer();
    types(&composer, "@");
    takes(&composer, 0);
    composer
        .writing
        .caret_at(Some(composer.writing.text().len()));
    types(&composer, "and @");
    takes(&composer, 1);
    composer
        .writing
        .caret_at(Some(composer.writing.text().len()));
    assert_eq!(composer.writing.text(), "@Bo and @Sam (0003) ");
    types(&composer, "@");
    assert!(composer.writing.offered().is_some());
}
