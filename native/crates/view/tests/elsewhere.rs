//! Whether something waits in a chat that is not open.

mod common;

use common::NOW;
use common::app::app_of;
use serde_json::json;
use snowdrop_core::stores::conversations::Unread;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::{Conversation, MuteState};
use snowdrop_view::waits_elsewhere;

#[test]
fn a_chat_that_is_not_open_waits_with_what_is_new_there() {
    let time = TestRuntime::starting_at(NOW);
    let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
    let app = app.app();
    let stores = &app.stores;
    let [open, other] = ["open", "other"]
        .map(|name| Conversation::group(ConversationId::group(name), name, Vec::new()));
    let (open, other) = (open.id.clone(), {
        let id = other.id.clone();
        stores
            .conversations
            .update(|chats| chats.upsert_many([open, other]));
        id
    });
    stores.ui.update(|ui| ui.select_conversation(&open, None));
    let new = |chat, count, mentions| {
        let unread = Unread { count, mentions };
        stores
            .conversations
            .update(|chats| chats.set_unread(chat, unread));
    };
    let mute = |state| {
        stores.local.update(|local| local.set_muted(&other, state));
    };
    let mark = |marked| {
        stores
            .local
            .update(|local| local.set_marked_unread(&other, marked));
    };
    let waits = || waits_elsewhere(stores, NOW);

    new(&open, 3, 1);
    assert!(!waits(), "the open one is seen");
    new(&other, 1, 0);
    assert!(waits());
    mute(MuteState::Forever);
    assert!(!waits(), "a muted one is quiet");
    new(&other, 1, 1);
    assert!(waits(), "but not about a mention");
    new(&other, 0, 0);
    mark(true);
    assert!(!waits());
    mute(MuteState::Unmuted);
    assert!(waits(), "marked by hand");
    mark(false);
    assert!(!waits());
}
