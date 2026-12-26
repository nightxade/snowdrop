//! A chat deleted or blocked while a send is on its way, and changes that overlap.

use futures_channel::oneshot;
use snowdrop_core::archive::Step;
use snowdrop_core::backend::{EditResult, Event, MessageRef};
use snowdrop_core::services::send::OutgoingDraft;
use snowdrop_domain::Message;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::MessageStatus;

use crate::fixture::*;

fn hi() -> OutgoingDraft {
    OutgoingDraft::text(chat(), "hi")
}

fn assert_nothing_left(f: &mut Fixture) {
    assert!(f.list().is_empty(), "shown");
    assert!(f.history().is_empty(), "stored");
    assert!(f.outbox().is_empty(), "to be sent");
    assert!(f.is_idle(), "held");
}

/// Holds the `at`th call to the history, deletes the chat while it waits, and goes on.
fn delete_chat_during(at: usize) -> Fixture {
    let mut f = Fixture::new();
    let (release, held) = oneshot::channel();
    let passing = std::iter::repeat_with(|| Step::Pass).take(at);
    f.app.archive.script(passing.chain([Step::Hold(held)]));
    f.begin(f.send.send(hi()));
    f.delete_chat();
    release.send(()).unwrap();
    f.settle();
    f
}

#[test]
fn a_chat_deleted_at_any_step_of_a_send_stays_empty() {
    // Storing it; starting; recording it; what follows that.
    for at in 1..=4 {
        let mut f = delete_chat_during(at);
        assert_nothing_left(&mut f);
        let sends = usize::from(at > 2);
        assert_eq!(f.asked("send").len(), sends, "step {at}");
    }
}

#[test]
fn what_a_send_writes_after_its_chat_was_emptied_goes_too() {
    for at in 1..=4 {
        let mut f = Fixture::new();
        let (release, held) = oneshot::channel();
        let passing = std::iter::repeat_with(|| Step::Pass).take(at);
        f.app.archive.script(passing.chain([Step::Hold(held)]));
        f.begin(f.send.send(hi()));
        // The history was cleared before this was written, so only the send can remove it.
        f.send.forget_chat(&chat());
        release.send(()).unwrap();
        f.settle();
        assert_nothing_left(&mut f);
    }
}

#[test]
fn a_chat_deleted_during_the_call_hears_nothing_of_how_it_ended() {
    for answer in [Ok(sent(SENT)), Err(untrusted()), Err(down())] {
        let mut f = Fixture::new();
        let held = f.backend.send.held();
        f.begin(f.send.send(hi()));
        assert!(f.edit(&f.last().id, "changed"));
        // Another chat's deletion is nothing to it, nor is a click on Discard now.
        f.send.forget_chat(&dm());
        f.wait(f.send.discard(&chat(), "n1")).unwrap();
        assert_eq!(f.last().body, "changed");
        f.delete_chat();
        held.send(answer).unwrap();
        f.settle();
        assert_nothing_left(&mut f);
        assert!(f.blocked.borrow().is_empty());
        assert!(f.asked("edit").is_empty());
    }
}

#[test]
fn a_chat_deleted_takes_only_its_own_messages() {
    let mut f = Fixture::new();
    f.backend.send.once(Err(down()));
    f.wait(f.send.send(hi())).unwrap();
    f.send.forget_chat(&dm());
    f.wait(f.send.retry("n1")).unwrap();
    assert_eq!(f.last().status, MessageStatus::Sent);
    let held = f.backend.send.held();
    f.begin(f.send.send(hi()));
    f.send.forget_chat(&dm());
    held.send(Ok(sent(SENT + 1))).unwrap();
    f.settle();
    assert_eq!(f.list().len(), 2);
    assert!(f.list().iter().all(|m| m.status == MessageStatus::Sent));
}

#[test]
fn a_chat_deleted_while_changes_wait_gets_none_of_them() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    let reacting = f.backend.react.held();
    f.begin(f.send.send(hi()));
    let pending = f.last();
    f.wait(f.send.react(&pending, "👍", false)).unwrap();
    f.wait(f.send.react(&pending, "🎯", false)).unwrap();
    assert!(f.edit(&pending.id, "changed"));
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    f.delete_chat();
    reacting.send(Ok(())).unwrap();
    f.settle();
    let told = f.asked("");
    assert_eq!(told.iter().filter(|a| a.starts_with("react")).count(), 1);
    assert!(!told.iter().any(|a| a.starts_with("edit")), "{told:?}");
    assert!(f.history().is_empty() && f.outbox().is_empty() && f.is_idle());
}

#[test]
fn a_chat_blocked_while_the_message_is_stored_is_not_written_to() {
    let mut f = Fixture::new();
    let (release, held) = oneshot::channel();
    f.app.archive.script([Step::Hold(held)]);
    f.begin(f.send.send(hi()));
    f.block(true);
    release.send(()).unwrap();
    f.settle();
    assert!(f.asked("send").is_empty());
    let row = f.last();
    assert_eq!(row.status, MessageStatus::Failed);
    assert!(row.failure_reason.is_some());
}

#[test]
fn everything_on_its_way_can_be_waited_for() {
    let mut f = Fixture::new();
    let answers = [f.backend.send.held(), f.backend.send.held()];
    f.begin(f.send.send(hi()));
    f.begin(f.send.send(hi()));
    let send = f.send.clone();
    let settled = f.begin(async move { send.settled().await });
    let [one, two] = answers;
    one.send(Ok(sent(SENT))).unwrap();
    f.settle();
    assert!(settled.borrow().is_none());
    two.send(Err(silent())).unwrap();
    f.settle();
    assert!(settled.borrow().is_some());
}

// Changes to a message that was sent

fn react(
    f: &mut Fixture,
    target: &Message,
    emoji: &str,
) -> std::rc::Rc<std::cell::RefCell<Option<snowdrop_core::Result<bool>>>> {
    f.begin(f.send.react(target, emoji, false))
}

#[test]
fn reactions_reach_the_backend_in_the_order_made() {
    let mut f = Fixture::new();
    let mine = f.sent_text("hi");
    let slow = f.backend.react.held();
    let first = react(&mut f, &mine, "👍");
    let second = f.begin(f.send.react(&mine, "👍", true));
    assert_eq!(f.asked("react").len(), 1);
    slow.send(Ok(())).unwrap();
    f.settle();
    assert_eq!(f.asked("react").len(), 1);
    assert!(first.take().unwrap().unwrap() && second.take().unwrap().unwrap());
    assert!(f.last().reactions.is_empty());
    assert!(f.stored(&mine.id).unwrap().reactions.is_empty());
}

#[test]
fn reactions_behind_one_that_got_no_answer_fail_with_it() {
    let mut f = Fixture::new();
    let mine = f.sent_text("hi");
    let slow = f.backend.react.held();
    let all = ["A", "B", "C"].map(|emoji| react(&mut f, &mine, emoji));
    slow.send(Err(silent())).unwrap();
    f.settle();
    assert!(all.iter().all(|r| !r.take().unwrap().unwrap()));
    assert_eq!(f.asked("react").len(), 1);
    assert!(f.last().reactions.is_empty());
    // The next one is tried again.
    react(&mut f, &mine, "D");
    assert_eq!(f.asked("react").len(), 1);
}

#[test]
fn a_reaction_that_was_refused_does_not_stop_the_next() {
    let mut f = Fixture::new();
    let mine = f.sent_text("hi");
    let slow = f.backend.react.held();
    let first = react(&mut f, &mine, "A");
    let second = react(&mut f, &mine, "B");
    slow.send(Err(no())).unwrap();
    f.settle();
    assert!(!first.take().unwrap().unwrap() && second.take().unwrap().unwrap());
    assert_eq!(f.last().reactions[0].emoji, "B");
}

#[test]
fn a_reaction_waiting_on_the_send_goes_before_one_made_after_it() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    f.begin(f.send.send(hi()));
    let slow = f.backend.react.held();
    let pending = f.last();
    react(&mut f, &pending, "A");
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    let real = f.last();
    react(&mut f, &real, "B");
    let told = f.asked("react");
    assert!(told.len() == 1 && told[0].contains("\"A\""), "{told:?}");
    slow.send(Ok(())).unwrap();
    f.settle();
    assert!(f.asked("react")[0].contains("\"B\""));
    assert_eq!(f.last().reactions[0].emoji, "B");
}

fn edited(at: Millis) -> EditResult {
    EditResult {
        sent_at: at,
        preview: None,
    }
}

fn begin_edit(f: &mut Fixture, target: &Message, text: &str) {
    use snowdrop_core::services::send::EditPreview::Keep;
    let edit = f
        .send
        .edit(&chat(), &target.id, text.into(), Vec::new(), Keep);
    f.begin(edit);
}

#[test]
fn an_edit_that_fails_does_not_undo_a_later_one() {
    let mut f = Fixture::new();
    let mine = f.sent_text("orig");
    let first = f.backend.edit.held();
    begin_edit(&mut f, &mine, "one");
    f.advance(10);
    assert!(f.edit(&mine.id, "two"));
    first.send(Err(no())).unwrap();
    f.settle();
    assert_eq!(f.last().body, "two");
    assert_eq!(f.stored(&mine.id).unwrap().body, "two");
    assert!(f.is_idle());
}

#[test]
fn a_later_edit_that_fails_goes_back_to_what_was_accepted() {
    for accepted in [false, true] {
        let mut f = Fixture::new();
        let mine = f.sent_text("orig");
        let first = f.backend.edit.held();
        let second = f.backend.edit.held();
        begin_edit(&mut f, &mine, "one");
        f.advance(10);
        begin_edit(&mut f, &mine, "two");
        first
            .send(if accepted {
                Ok(edited(SENT + 9))
            } else {
                Err(no())
            })
            .unwrap();
        f.settle();
        assert_eq!(f.last().body, "two");
        second.send(Err(no())).unwrap();
        f.settle();
        let body = if accepted { "one" } else { "orig" };
        assert_eq!(f.last().body, body);
        assert_eq!(f.stored(&mine.id).unwrap().body, body);
        assert!(f.is_idle());
    }
}

#[test]
fn an_edit_that_waited_on_the_send_does_not_undo_a_later_one() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    f.begin(f.send.send(OutgoingDraft::text(chat(), "orig")));
    let first = f.backend.edit.held();
    let pending = f.last();
    begin_edit(&mut f, &pending, "one");
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    f.advance(10);
    let real = f.last();
    assert!(!real.id.is_pending());
    assert!(f.edit(&real.id, "two"));
    first.send(Err(no())).unwrap();
    f.settle();
    assert_eq!(f.last().body, "two");
    assert_eq!(f.stored(&real.id).unwrap().body, "two");
    assert!(f.is_idle());
}

#[test]
fn a_delete_that_fails_does_not_undo_a_later_one() {
    let mut f = Fixture::new();
    let mine = f.sent_text("orig");
    let first = f.backend.delete.held();
    f.begin(f.send.delete_for_everyone(&mine));
    assert!(f.wait(f.send.delete_for_everyone(&mine)).unwrap());
    first.send(Err(no())).unwrap();
    f.settle();
    assert!(f.last().deleted);
    assert!(f.stored(&mine.id).unwrap().deleted);
}

#[test]
fn a_failed_delete_brings_everything_back() {
    let mut f = Fixture::new();
    let mine = Message {
        unshown_attachment_ids: Some(vec!["a1".into()]),
        pinned: Some(true),
        ..message_from("me", NOW, "keep me")
    };
    f.deliver(mine);
    let before = f.last();
    f.backend.delete.once(Err(no()));
    f.wait(f.send.delete_for_everyone(&before)).unwrap();
    assert_eq!(f.last(), before);
}

#[test]
fn a_failed_delete_keeps_what_happened_meanwhile() {
    let mut f = Fixture::new();
    let mine = f.sent_text("keep me");
    let target = MessageRef::to(&mine);
    let react = |who: &str, at, remove| Event::Reaction {
        chat: chat(),
        target: target.clone(),
        reaction: reaction(who, "👍", at),
        remove,
        server_at: None,
    };
    f.emit(&react("ana", NOW + 10, false));
    f.emit(&react("bo", NOW + 10, false));
    let with_both = f.last();
    let deleting = f.backend.delete.held();
    f.begin(f.send.delete_for_everyone(&with_both));
    assert!(f.last().deleted && f.last().body.is_empty());
    // Bo takes theirs back; Ana's stays.
    f.emit(&react("bo", NOW + 11, true));
    deleting.send(Err(no())).unwrap();
    f.settle();
    let after = f.last();
    assert!(!after.deleted);
    assert_eq!(after.body, "keep me");
    let who: Vec<_> = after
        .reactions
        .iter()
        .map(|r| r.author_id.as_str())
        .collect();
    assert_eq!(who, ["ana"]);
}
