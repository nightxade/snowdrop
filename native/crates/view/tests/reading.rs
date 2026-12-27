//! An open chat is read when its end is on screen and the user looks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::rc::Rc;

use common::app::app_of;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::stores::conversations::Unread;
use snowdrop_core::stores::ui::{Modal, Ui};
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::Conversation;
use snowdrop_view::{Line, Opening, Position, Reading, Shows, pages_wanted};

const END: Position = Position {
    follows: true,
    at_end: true,
    far: false,
    divider: None,
};

struct Chat {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    id: ConversationId,
}

impl Chat {
    /// One with something unread, open in a window that is being used.
    fn open() -> Self {
        let mut time = TestRuntime::starting_at(common::NOW);
        let spaces = json!({ "spaces": {}, "order": [], "assignments": {} });
        let (app, _) = app_of(&time, &spaces, []);
        let id = ConversationId::group("walks");
        let group = Conversation::group(id.clone(), "Walks".to_owned(), vec!["me".into()]);
        app.stores.conversations.update(|c| c.upsert_many([group]));
        app.stores.ui.update(|ui| {
            ui.set_window_focused(true);
            ui.select_conversation(&id, None);
        });
        time.settle();
        let chat = Self { time, app, id };
        chat.receive();
        chat
    }

    fn receive(&self) {
        let conversations = &self.app.stores.conversations;
        let unread = Unread {
            count: 2,
            mentions: 0,
        };
        conversations.update(|c| c.set_unread(&self.id, unread));
    }

    fn is_read(&mut self) -> bool {
        self.time.settle();
        self.app.stores.conversations.get().unread(&self.id) == Unread::default()
    }

    fn mark(&self, on: bool) {
        let local = &self.app.stores.local;
        local.update(|l| l.set_marked_unread(&self.id, on));
    }

    fn scrolled_up(&self) -> bool {
        self.app.stores.ui.get().scrolled_up(&self.id)
    }
}

#[test]
fn a_chat_is_read_once_its_end_is_on_screen() {
    let mut chat = Chat::open();
    let reading = Reading::new(&chat.app, chat.id.clone());
    assert!(chat.scrolled_up() && !chat.is_read());
    reading.moved_to(Position {
        follows: true,
        at_end: false,
        ..END
    });
    assert!(!chat.scrolled_up() && !chat.is_read());
    reading.moved_to(END);
    assert!(chat.is_read());
    chat.receive();
    assert!(chat.is_read());
    reading.moved_to(Position::default());
    chat.receive();
    assert!(!chat.is_read());
}

#[test]
fn nothing_is_read_while_the_user_looks_elsewhere() {
    let mut chat = Chat::open();
    chat.app.stores.ui.update(|ui| ui.set_window_focused(false));
    let reading = Reading::new(&chat.app, chat.id.clone());
    reading.moved_to(END);
    assert!(!chat.is_read());
    let settings = Modal::Settings { page: None };
    chat.app.stores.ui.update(|ui| {
        ui.open_modal(settings);
        ui.set_window_focused(true);
    });
    assert!(!chat.is_read());
    chat.app.stores.ui.update(Ui::close_modal);
    assert!(chat.is_read());
}

#[test]
fn a_chat_marked_as_unread_waits_for_the_user() {
    let mut chat = Chat::open();
    chat.mark(true);
    let reading = Reading::new(&chat.app, chat.id.clone());
    reading.moved_to(END);
    assert!(!chat.is_read());
    chat.mark(false);
    assert!(chat.is_read());
}

#[test]
fn a_chat_that_closed_is_not_scrolled_up() {
    let chat = Chat::open();
    let reading = Reading::new(&chat.app, chat.id.clone());
    assert!(chat.scrolled_up());
    drop(reading);
    assert!(!chat.scrolled_up());
}

#[test]
fn it_opens_at_what_is_new_unless_that_is_on_screen_from_the_end() {
    let lines = |before: usize, after: usize| -> Vec<Line> {
        let message = |at: usize| Line {
            key: at.to_string(),
            shows: Shows::Day(String::new()),
        };
        let new = Line {
            key: "new".to_owned(),
            shows: Shows::New,
        };
        (0..before)
            .map(message)
            .chain([new])
            .chain((0..after).map(message))
            .collect()
    };
    assert_eq!(Opening::of(&lines(30, 11)), Opening::End);
    let new = Opening::New("new".to_owned());
    assert_eq!(Opening::of(&lines(30, 12)), new);
    assert_eq!(Opening::of(&lines(0, 60)), new);
    assert_eq!(Opening::of(&[]), Opening::End);
}

#[test]
fn a_page_is_asked_for_before_the_reader_is_there() {
    assert_eq!(pages_wanted(24, 40, 100), (true, false));
    assert_eq!(pages_wanted(25, 74, 100), (false, false));
    assert_eq!(pages_wanted(25, 75, 100), (false, true));
    assert_eq!(pages_wanted(0, 3, 4), (true, true));
}
