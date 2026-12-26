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
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::Conversation;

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
