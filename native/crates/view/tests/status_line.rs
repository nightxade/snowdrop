//! What the line at the bottom of the boxed layout says.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::time::Duration;

use serde_json::json;
use snowdrop_core::stores::conversations::Unread;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::{ConnectionStatus, Conversation};
use snowdrop_view::StatusLine;

#[test]
fn it_says_where_the_user_is_what_is_unread_and_how_the_connection_is() {
    let mut time = TestRuntime::starting_at(common::NOW);
    let (app, _) = common::app::app_of(&time, &json!({"spaces":{},"rail":[]}), []);
    let line = StatusLine::new(&app);
    let says = || {
        let says = line.says.get();
        (says.chat.clone(), says.unread.clone(), says.link)
    };
    let is = |chat: &str, unread: &str, link| (chat.to_owned(), unread.to_owned(), link);
    assert_eq!(says(), is("no conversation", "0 unread", "online"));

    let id = ConversationId::group("walks");
    let group = Conversation::group(id.clone(), "Walks".to_owned(), vec!["me".into()]);
    let chats = &app.stores.conversations;
    chats.update(|chats| chats.upsert_many([group.clone()]));
    app.stores.ui.update(|ui| ui.select_conversation(&id, None));
    chats.update(|chats| {
        chats.set_unread(
            &id,
            Unread {
                count: 3,
                mentions: 0,
            },
        );
    });
    time.advance(Duration::from_secs(1));
    assert_eq!(says(), is("Walks", "3 unread", "online"));

    chats.update(|chats| {
        chats.upsert_many([Conversation {
            title: "Long walks".to_owned(),
            ..group
        }]);
    });
    for (status, link) in [
        (ConnectionStatus::Connecting, "connecting…"),
        (ConnectionStatus::Offline, "offline"),
        (ConnectionStatus::Error, "connection error"),
    ] {
        app.stores.session.update(|s| s.set_link(status));
        assert_eq!(says(), is("Long walks", "3 unread", link));
    }
}
