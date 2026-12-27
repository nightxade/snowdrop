//! Stepping an answer or an edit through the messages of a chat.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::rc::Rc;

use common::app::app_of;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{MessageKind, MessageStatus};
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_view::compose::{Stepped, Toward, step_edit, step_reply};

const NOW: Millis = 1_790_770_800_000;
const HOUR: Millis = 3_600_000;

struct Here {
    app: Rc<Snowdrop>,
    chat: ConversationId,
}

impl Here {
    fn new() -> Self {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({ "spaces": {}, "rail": [] }), []);
        let chat = ConversationId::group("g1");
        let members = ["me", "bo"].map(Into::into).to_vec();
        let group = Conversation::group(chat.clone(), "Walks".to_owned(), members);
        app.stores.conversations.update(|c| c.upsert(group));
        app.stores.local.update(|l| l.mark_accepted(&chat, 1));
        app.stores
            .messages
            .update(|m| m.replace_window(&chat, Vec::new(), false, false));
        Self { app, chat }
    }

    fn wrote(&self, who: &str, ago: Millis) -> MessageId {
        let mut message = Message::new(self.chat.clone(), who.into(), NOW - ago);
        "a text".clone_into(&mut message.body);
        message.status = MessageStatus::Sent;
        let id = message.id.clone();
        self.app.stores.messages.update(|m| m.append_live(message));
        id
    }

    fn change(&self, id: &MessageId, change: impl FnOnce(&mut Message)) {
        let messages = &self.app.stores.messages;
        messages.update(|m| m.update(&self.chat, id, change));
    }

    fn reply(&self, toward: Toward) -> Stepped {
        step_reply(&self.app, &self.chat, toward)
    }

    fn edit(&self, toward: Toward) -> Stepped {
        step_edit(&self.app, &self.chat, toward)
    }

    fn answered(&self) -> Option<MessageId> {
        let ui = self.app.stores.ui.get();
        ui.reply(&self.chat).map(|reply| reply.to.clone())
    }

    fn edited(&self) -> Option<(MessageId, Option<String>)> {
        let ui = self.app.stores.ui.get();
        ui.editing().map(|e| (e.message.clone(), e.draft.clone()))
    }
}

use Toward::{Newer, Older};

#[test]
fn an_answer_goes_from_message_to_message_and_ends_past_the_newest() {
    let here = Here::new();
    assert_eq!(here.reply(Older), Stepped::Nowhere);
    let [first, second, third] = [3, 2, 1].map(|ago| here.wrote("bo", ago * 1000));
    assert_eq!(here.reply(Newer), Stepped::Nowhere);
    assert_eq!(here.reply(Older), Stepped::To(third.clone()));
    assert_eq!(here.reply(Older), Stepped::To(second.clone()));
    assert_eq!(here.answered(), Some(second.clone()));
    assert_eq!(here.reply(Older), Stepped::To(first.clone()));
    // It stays on the oldest, and more may be loaded.
    assert_eq!(here.reply(Older), Stepped::AtOldest);
    assert_eq!(here.answered(), Some(first));
    assert_eq!(here.reply(Newer), Stepped::To(second));
    assert_eq!(here.reply(Newer), Stepped::To(third));
    assert_eq!(here.reply(Newer), Stepped::Past);
    assert_eq!(here.answered(), None);
}

#[test]
fn what_cannot_be_answered_is_passed_over() {
    let here = Here::new();
    let ids = [6, 5, 4, 3, 2, 1].map(|ago| here.wrote("me", ago * 1000));
    here.change(&ids[1], |m| m.kind = MessageKind::System);
    here.change(&ids[3], |m| m.deleted = true);
    here.change(&ids[5], |m| m.status = MessageStatus::Failed);
    assert_eq!(here.reply(Older), Stepped::To(ids[4].clone()));
    assert_eq!(here.reply(Older), Stepped::To(ids[2].clone()));
    assert_eq!(here.reply(Older), Stepped::To(ids[0].clone()));
    assert_eq!(here.reply(Newer), Stepped::To(ids[2].clone()));
}

#[test]
fn an_answer_to_one_that_is_not_loaded_starts_over() {
    let here = Here::new();
    let newest = here.wrote("bo", 1000);
    let gone = MessageId::new(&"bo".into(), NOW - HOUR);
    let ui = &here.app.stores.ui;
    ui.update(|ui| ui.set_reply(&here.chat, Some(gone.clone()), None));
    assert_eq!(here.reply(Newer), Stepped::Nowhere);
    assert_eq!(here.answered(), Some(gone));
    assert_eq!(here.reply(Older), Stepped::To(newest));
}

#[test]
fn where_nothing_can_be_written_nothing_is_answered_or_edited() {
    let here = Here::new();
    here.wrote("me", 1000);
    let left = Conversation {
        left: true,
        ..Conversation::group(here.chat.clone(), "Walks".to_owned(), Vec::new())
    };
    here.app.stores.conversations.update(|c| c.upsert(left));
    assert_eq!(here.reply(Older), Stepped::Nowhere);
    assert_eq!(here.edit(Older), Stepped::Nowhere);
}

#[test]
fn an_edit_goes_through_ones_own_messages_of_a_day() {
    let here = Here::new();
    here.wrote("me", 30 * HOUR);
    let first = here.wrote("me", 3000);
    here.wrote("bo", 2000);
    let second = here.wrote("me", 1000);
    assert_eq!(here.edit(Newer), Stepped::Nowhere);
    assert_eq!(here.edit(Older), Stepped::To(second.clone()));
    assert_eq!(here.edit(Older), Stepped::To(first.clone()));
    assert_eq!(here.edit(Older), Stepped::Nowhere);
    assert_eq!(here.edited(), Some((first, None)));
    assert_eq!(here.edit(Newer), Stepped::To(second));
    assert_eq!(here.edit(Newer), Stepped::Past);
    assert_eq!(here.edited(), None);
}

#[test]
fn what_was_typed_into_an_edit_comes_back_with_it() {
    let here = Here::new();
    let older = here.wrote("me", 2000);
    let newer = here.wrote("me", 1000);
    here.edit(Older);
    let ui = &here.app.stores.ui;
    ui.update(|ui| ui.set_edit_draft("half a word".to_owned()));
    here.edit(Older);
    assert_eq!(here.edited(), Some((older, None)));
    let typed = Some((newer, Some("half a word".to_owned())));
    here.edit(Newer);
    assert_eq!(here.edited(), typed);
    here.edit(Newer);
    assert_eq!(here.edited(), None);
    here.edit(Older);
    assert_eq!(here.edited(), typed);
}
