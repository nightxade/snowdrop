//! The lines the app writes into a chat.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::rc::Rc;

use snowdrop_core::services::App;
use snowdrop_core::services::system_line::{SystemLine, add_local_system_line};
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_domain::message::{MessageKind, MessageStatus};
use snowdrop_domain::{ConversationId, Message};

const NOW: i64 = 1_000_000;

struct Fixture {
    time: TestRuntime,
    app: Rc<App>,
}

fn chat() -> ConversationId {
    ConversationId::group("default")
}

impl Fixture {
    fn new() -> Self {
        let time = TestRuntime::starting_at(NOW);
        let backend = FakeBackend::new(contact("me"), []);
        let app = app(&time, &backend);
        app.stores
            .conversations
            .update(|c| c.upsert(common::group("default")));
        app.stores
            .messages
            .update(|m| m.replace_window(&chat(), Vec::new(), false, false));
        Self { time, app }
    }

    fn add(&mut self, line: SystemLine) -> Message {
        let work = add_local_system_line(&self.app, line);
        self.time.block_on(work).unwrap();
        let shown = self.app.stores.messages.get();
        shown
            .window(&chat())
            .unwrap()
            .messages()
            .last()
            .unwrap()
            .as_ref()
            .clone()
    }

    fn preview(&self) -> Option<String> {
        let conversations = self.app.stores.conversations.get();
        let latest = conversations.last_message(&chat());
        latest.and_then(|m| m.system_text.clone())
    }
}

fn line(at: Option<i64>, previewless: bool) -> SystemLine {
    SystemLine {
        previewless,
        at,
        ..SystemLine::new(chat(), "me".into(), "Something happened".into(), "thing")
    }
}

#[test]
fn a_line_is_stored_shown_and_previewed() {
    let mut f = Fixture::new();
    let written = f.add(line(None, false));
    assert_eq!(written.id.as_str(), format!("me:{NOW}:sys:thing"));
    assert_eq!((written.sent_at, written.received_at), (NOW, NOW));
    assert_eq!(written.kind, MessageKind::System);
    assert_eq!(written.status, MessageStatus::Sent);
    assert_eq!(f.preview().as_deref(), Some("Something happened"));
}

#[test]
fn a_line_can_be_of_an_earlier_time_and_stay_out_of_the_preview() {
    let mut f = Fixture::new();
    let written = f.add(line(Some(9), true));
    assert_eq!((written.sent_at, written.received_at), (9, NOW));
    assert_eq!(written.id.as_str(), "me:9:sys:thing");
    assert_eq!(f.preview(), None);
}

#[test]
fn the_same_line_again_is_the_same_line() {
    let mut f = Fixture::new();
    f.add(line(Some(9), false));
    f.add(line(Some(9), false));
    let work = f.app.archive.run(|h| h.count(&chat()));
    assert_eq!(f.time.block_on(work).unwrap(), 1);
}
