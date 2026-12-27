//! What the user does from menus. The recording in `crates/view` has the rest: what each choice
//! changes when all goes well.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::rc::Rc;

use common::{Disk, Fixture};
use snowdrop_app::actions::Action;
use snowdrop_core::backend::Feature;
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::records::Records;
use snowdrop_core::services::send::OutgoingDraft;
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::message::MessageStatus;

fn walks() -> ConversationId {
    ConversationId::group("walks")
}

fn books() -> ConversationId {
    ConversationId::group("books")
}

/// Two groups, on a backend that does as told.
fn fixture(change: impl Fn(&mut Conversation)) -> Fixture {
    let disk = Rc::new(Disk::default());
    let settings = r#"{"v":2,"data":{"connection":{"backend":"signal-cli","account":"me"}}}"#;
    disk.set("snowdrop.settings", settings).unwrap();
    let mut f = Fixture::on(disk);
    let features = [Feature::ConversationSettings];
    f.fake.features.set(features.into_iter().collect());
    let groups = [walks(), books()].map(|id| {
        let mut group = Conversation::group(id, "A group", vec!["me".into()]);
        change(&mut group);
        group
    });
    f.fake.conversations.always(Ok(groups.to_vec()));
    f.start().unwrap();
    f.fake.take_asked();
    f
}

fn act(f: &mut Fixture, action: Action) {
    f.app.act(action);
    f.time.settle();
}

fn undo(f: &Fixture) {
    let run = {
        let ui = f.app.stores.ui.get();
        let action = ui.toasts().last().unwrap().action.clone();
        action.unwrap().run
    };
    run();
}

fn archived(f: &Fixture) -> Vec<ConversationId> {
    let local = f.app.stores.local.get();
    let mut chats = vec![walks(), books()];
    chats.retain(|chat| local.conversation(chat).is_some_and(|c| c.archived));
    chats
}

#[test]
fn a_timer_that_could_not_be_set_is_told() {
    let mut f = fixture(|_| {});
    let down = Error::new(ErrorKind::Unreachable, "down");
    f.fake.set_expire_timer.once(Err(down));
    act(&mut f, Action::SetTimer(walks(), 3600));
    let told = "Couldn’t change disappearing messages. Check the connection and try again.";
    assert_eq!(f.toasts(), [told]);
    assert_eq!(f.fake.take_asked().len(), 1);
}

#[test]
fn the_timer_of_a_group_the_user_left_is_not_asked_for() {
    let mut f = fixture(|group| group.left = true);
    act(&mut f, Action::SetTimer(walks(), 3600));
    assert_eq!(f.toasts(), ["You left this group."]);
    assert!(f.fake.take_asked().is_empty());
}

#[test]
fn undo_leaves_a_chat_that_came_back_by_itself() {
    let mut f = fixture(|_| {});
    act(&mut f, Action::Pin(walks()));
    act(&mut f, Action::Archive(walks()));
    act(&mut f, Action::Archive(books()));
    assert_eq!(archived(&f), [walks(), books()]);
    act(&mut f, Action::Unarchive(walks()));
    undo(&f);
    assert!(archived(&f).is_empty());
    let local = f.app.stores.local.get();
    // It was pinned, but is not put back as it was.
    assert!(!local.conversation(&walks()).unwrap().pinned);
}

#[test]
fn archiving_after_the_toast_is_gone_starts_a_new_one() {
    let mut f = fixture(|_| {});
    act(&mut f, Action::Archive(walks()));
    let toast = f.app.stores.ui.get().toasts()[0].id;
    f.app.stores.ui.update(|ui| ui.dismiss_toast(toast));
    act(&mut f, Action::Archive(books()));
    let told = "Conversation archived. Find it under Archived chats at the bottom of the list.";
    assert_eq!(f.toasts(), [told]);
    undo(&f);
    assert_eq!(archived(&f), [walks()]);
}

#[test]
fn a_badge_held_while_catching_up_goes_when_its_chat_is_marked_read() {
    let mut f = fixture(|_| {});
    f.app.stores.session.update(|s| s.set_catching_up(true));
    act(&mut f, Action::MarkRead(walks()));
    assert_eq!(f.app.stores.session.get().held_released(), [walks()]);
}

/// Has a message fail to go out, and gives its nonce.
fn fail_to_send(f: &mut Fixture) -> String {
    f.open(&walks());
    f.time.settle();
    let down = Error::new(ErrorKind::Unreachable, "down");
    f.fake.send.once(Err(down));
    f.wait(|app| async move {
        let sent = app.send.send(OutgoingDraft::text(walks(), "hello"));
        let _ = sent.await;
    });
    f.fake.take_asked();
    let messages = f.app.stores.messages.get();
    let row = messages.window(&walks()).unwrap().messages()[0].clone();
    assert_eq!(row.status, MessageStatus::Failed);
    row.nonce.clone().unwrap()
}

#[test]
fn a_failed_message_goes_out_once_however_often_retry_is_pressed() {
    let mut f = fixture(|_| {});
    let nonce = fail_to_send(&mut f);
    f.app.act(Action::Retry(nonce.clone()));
    act(&mut f, Action::Retry(nonce));
    let asked = f.fake.take_asked();
    assert_eq!(asked.iter().filter(|a| a.starts_with("send")).count(), 1);
    let messages = f.app.stores.messages.get();
    let window = messages.window(&walks()).unwrap();
    assert_eq!(window.messages().len(), 1);
    assert_ne!(window.messages()[0].status, MessageStatus::Failed);
    assert!(f.toasts().is_empty());
}

#[test]
fn a_retry_in_a_group_the_user_left_says_why_not() {
    let mut f = fixture(|_| {});
    let nonce = fail_to_send(&mut f);
    f.app.stores.conversations.update(|c| {
        let mut group = Conversation::group(walks(), "A group", vec!["me".into()]);
        group.left = true;
        c.upsert(group);
    });
    act(&mut f, Action::Retry(nonce));
    assert!(f.fake.take_asked().is_empty());
    assert_eq!(f.toasts().len(), 1);
    assert_ne!(f.toasts(), ["Couldn't send that message"]);
}

#[test]
fn a_discarded_message_is_gone_and_cannot_be_retried() {
    let mut f = fixture(|_| {});
    let nonce = fail_to_send(&mut f);
    act(&mut f, Action::Discard(walks(), nonce.clone()));
    act(&mut f, Action::Retry(nonce));
    let messages = f.app.stores.messages.get();
    assert!(messages.window(&walks()).unwrap().messages().is_empty());
    assert!(f.fake.take_asked().iter().all(|a| !a.starts_with("send")));
}

#[test]
fn a_retry_that_may_have_gone_out_says_so_on_the_message() {
    let mut f = fixture(|_| {});
    let nonce = fail_to_send(&mut f);
    let late = Error::new(ErrorKind::Timeout, "late");
    f.fake.send.once(Err(late));
    act(&mut f, Action::Retry(nonce));
    let messages = f.app.stores.messages.get();
    let row = &messages.window(&walks()).unwrap().messages()[0];
    assert!(row.status == MessageStatus::Failed && row.send_unconfirmed);
    assert!(f.toasts().is_empty());
}
